//! A tokio stream over a raw, non-blocking socket file descriptor.
//!
//! tokio has no AF_VSOCK support, so the kernel vsock transport creates the socket with
//! libc, sets its buffer options before `connect`, and wraps the fd in [`FdStream`]. The
//! generic part (non-blocking connect, read/write) is plain POSIX and is exercised in the
//! tests with an AF_UNIX socket; only the vsock address and socket options are Linux-only.

// Outside Linux the generic code is only reached from the tests.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::pin::Pin;
use std::task::{ready, Context, Poll};

use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// A connected stream socket driven by tokio's reactor.
#[derive(Debug)]
pub(crate) struct FdStream {
    inner: AsyncFd<OwnedFd>,
}

fn cvt(ret: libc::c_int) -> io::Result<libc::c_int> {
    if ret < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(ret)
    }
}

/// Create a non-blocking, close-on-exec stream socket, run `setup` on it (socket options
/// that must precede `connect`), and start connecting.
///
/// Returns the fd and whether the connect is still in progress.
///
/// # Safety
/// `addr` must point to a valid socket address of `len` bytes for `domain`.
pub(crate) unsafe fn start_connect(
    domain: libc::c_int,
    addr: *const libc::sockaddr,
    len: libc::socklen_t,
    setup: impl FnOnce(RawFd) -> io::Result<()>,
) -> io::Result<(OwnedFd, bool)> {
    let raw = cvt(libc::socket(domain, libc::SOCK_STREAM, 0))?;
    let fd = OwnedFd::from_raw_fd(raw);
    let flags = cvt(libc::fcntl(raw, libc::F_GETFL))?;
    cvt(libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK))?;
    let fdflags = cvt(libc::fcntl(raw, libc::F_GETFD))?;
    cvt(libc::fcntl(raw, libc::F_SETFD, fdflags | libc::FD_CLOEXEC))?;
    setup(raw)?;
    if libc::connect(raw, addr, len) == 0 {
        return Ok((fd, false));
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EINPROGRESS) {
        Ok((fd, true))
    } else {
        Err(err)
    }
}

/// Finish a connect started by [`start_connect`]: wait for writability, then check `SO_ERROR`.
pub(crate) async fn finish_connect(fd: OwnedFd, pending: bool) -> io::Result<FdStream> {
    // SAFETY: `fd` is an open socket we own; AsyncFd takes ownership and OwnedFd's raw fd
    // never changes for its lifetime.
    let inner = unsafe { AsyncFd::register(fd) }?;
    if pending {
        let mut guard = inner.writable().await?;
        let mut err: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: valid fd, `err`/`len` point to a c_int-sized buffer.
        cvt(unsafe {
            libc::getsockopt(
                inner.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                &mut err as *mut libc::c_int as *mut libc::c_void,
                &mut len,
            )
        })?;
        // Keep the readiness: the socket is writable now, and clearing it without having seen
        // WouldBlock could make the first write wait for an edge that never comes.
        guard.retain_ready();
        if err != 0 {
            return Err(io::Error::from_raw_os_error(err));
        }
    }
    Ok(FdStream { inner })
}

impl AsyncRead for FdStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        loop {
            let mut guard = ready!(self.inner.poll_read_ready(cx))?;
            let unfilled = buf.initialize_unfilled();
            let res = guard.try_io(|inner| {
                // SAFETY: `unfilled` is a valid, initialized, writable buffer of this length.
                let n = unsafe {
                    libc::read(
                        inner.as_raw_fd(),
                        unfilled.as_mut_ptr() as *mut libc::c_void,
                        unfilled.len(),
                    )
                };
                if n < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(n as usize)
                }
            });
            match res {
                Ok(Ok(n)) => {
                    buf.advance(n);
                    return Poll::Ready(Ok(()));
                }
                Ok(Err(e)) => return Poll::Ready(Err(e)),
                Err(_would_block) => continue,
            }
        }
    }
}

impl AsyncWrite for FdStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        loop {
            let mut guard = ready!(self.inner.poll_write_ready(cx))?;
            let res = guard.try_io(|inner| {
                // SAFETY: `data` is a valid readable buffer of this length.
                let n = unsafe {
                    libc::write(
                        inner.as_raw_fd(),
                        data.as_ptr() as *const libc::c_void,
                        data.len(),
                    )
                };
                if n < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(n as usize)
                }
            });
            match res {
                Ok(r) => return Poll::Ready(r),
                Err(_would_block) => continue,
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        // SAFETY: valid fd.
        Poll::Ready(
            cvt(unsafe { libc::shutdown(self.inner.as_raw_fd(), libc::SHUT_WR) }).map(|_| ()),
        )
    }
}

/// Linux kernel vsock (`AF_VSOCK`) support.
#[cfg(target_os = "linux")]
pub(crate) mod vsock {
    use super::*;

    /// `AF_VSOCK` address family; also the socket-option level for vsock options.
    const AF_VSOCK: libc::c_int = 40;
    /// `SO_VM_SOCKETS_BUFFER_SIZE` from `<linux/vm_sockets.h>` (socat `setsockopt=40:0:...`).
    const SO_VM_SOCKETS_BUFFER_SIZE: libc::c_int = 0;
    /// `SO_VM_SOCKETS_BUFFER_MAX_SIZE` from `<linux/vm_sockets.h>` (socat `setsockopt=40:2:...`).
    const SO_VM_SOCKETS_BUFFER_MAX_SIZE: libc::c_int = 2;

    fn setsockopt_u64(
        fd: RawFd,
        level: libc::c_int,
        opt: libc::c_int,
        value: u64,
    ) -> io::Result<()> {
        // SAFETY: valid fd; value points to a u64 of the given size.
        cvt(unsafe {
            libc::setsockopt(
                fd,
                level,
                opt,
                &value as *const u64 as *const libc::c_void,
                std::mem::size_of::<u64>() as libc::socklen_t,
            )
        })
        .map(|_| ())
    }

    /// Connect to `cid:port`, after raising the send buffer to `buffer` bytes.
    ///
    /// The max size must be raised before the size (vphone-linux tools/vphoned.sh:20-26):
    /// Linux caps the send credit at the buffer and iOS only sends a credit update near its
    /// 512 KiB window, so request bodies over 256 KiB stall with the default buffer.
    pub(crate) async fn connect(cid: u32, port: u32, buffer: u64) -> io::Result<FdStream> {
        // SAFETY: sockaddr_vm is plain old data; all-zero is a valid initial value.
        let mut addr: libc::sockaddr_vm = unsafe { std::mem::zeroed() };
        addr.svm_family = AF_VSOCK as libc::sa_family_t;
        addr.svm_port = port;
        addr.svm_cid = cid;
        // SAFETY: addr is a valid sockaddr_vm of the stated length.
        let (fd, pending) = unsafe {
            start_connect(
                AF_VSOCK,
                &addr as *const libc::sockaddr_vm as *const libc::sockaddr,
                std::mem::size_of::<libc::sockaddr_vm>() as libc::socklen_t,
                |fd| {
                    setsockopt_u64(fd, AF_VSOCK, SO_VM_SOCKETS_BUFFER_MAX_SIZE, buffer)?;
                    setsockopt_u64(fd, AF_VSOCK, SO_VM_SOCKETS_BUFFER_SIZE, buffer)
                },
            )?
        };
        finish_connect(fd, pending).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn connect_unix(path: &std::path::Path) -> io::Result<FdStream> {
        use std::os::unix::ffi::OsStrExt;
        // SAFETY: sockaddr_un is POD.
        let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
        let bytes = path.as_os_str().as_bytes();
        assert!(bytes.len() < addr.sun_path.len());
        for (d, s) in addr.sun_path.iter_mut().zip(bytes) {
            *d = *s as libc::c_char;
        }
        let mut setup_ran = false;
        let (fd, pending) = unsafe {
            start_connect(
                libc::AF_UNIX,
                &addr as *const libc::sockaddr_un as *const libc::sockaddr,
                std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t,
                |_| {
                    setup_ran = true;
                    Ok(())
                },
            )?
        };
        assert!(setup_ran);
        finish_connect(fd, pending).await
    }

    #[tokio::test]
    async fn fd_stream_roundtrip_over_unix_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sock");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 5];
            s.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"hello");
            s.write_all(b"world").await.unwrap();
        });
        let mut c = connect_unix(&path).await.unwrap();
        c.write_all(b"hello").await.unwrap();
        let mut buf = [0u8; 5];
        c.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"world");
        server.await.unwrap();
    }

    /// A TCP connect to loopback goes through the EINPROGRESS path; the client then writes
    /// first, which hangs if write readiness was cleared after the connect.
    #[tokio::test]
    async fn fd_stream_pending_connect_then_write_first() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4];
            s.read_exact(&mut buf).await.unwrap();
            s.write_all(&buf).await.unwrap();
        });
        // SAFETY: sockaddr_in is POD.
        let mut addr: libc::sockaddr_in = unsafe { std::mem::zeroed() };
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd"))]
        {
            addr.sin_len = std::mem::size_of::<libc::sockaddr_in>() as u8;
        }
        addr.sin_family = libc::AF_INET as libc::sa_family_t;
        addr.sin_port = port.to_be();
        addr.sin_addr = libc::in_addr {
            s_addr: u32::from(std::net::Ipv4Addr::LOCALHOST).to_be(),
        };
        let (fd, pending) = unsafe {
            start_connect(
                libc::AF_INET,
                &addr as *const libc::sockaddr_in as *const libc::sockaddr,
                std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
                |_| Ok(()),
            )
            .unwrap()
        };
        assert!(
            pending,
            "non-blocking TCP connect should report EINPROGRESS"
        );
        let mut c = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            finish_connect(fd, pending),
        )
        .await
        .unwrap()
        .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), c.write_all(b"ping"))
            .await
            .unwrap()
            .unwrap();
        let mut buf = [0u8; 4];
        tokio::time::timeout(std::time::Duration::from_secs(5), c.read_exact(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&buf, b"ping");
        server.await.unwrap();
    }

    /// Real `AF_VSOCK` over the kernel's loopback transport (CID 1, `vsock_loopback`): a
    /// listener made with libc, then [`vsock::connect`] (including the buffer setsockopts)
    /// and a round trip. Where vsock is unavailable (Docker's default seccomp profile refuses
    /// `socket(AF_VSOCK)` with EPERM; kernels without vsock return EAFNOSUPPORT), it checks that `connect` fails promptly with an error instead.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn vsock_loopback_roundtrip_or_clean_error() {
        use std::time::Duration;
        const AF_VSOCK: libc::c_int = 40;
        const VMADDR_CID_ANY: u32 = u32::MAX;
        const VMADDR_PORT_ANY: u32 = u32::MAX;
        const VMADDR_CID_LOCAL: u32 = 1;
        // SAFETY: plain socket(2).
        let lfd = unsafe { libc::socket(AF_VSOCK, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0) };
        let listener = if lfd < 0 {
            Err(io::Error::last_os_error())
        } else {
            // SAFETY: lfd was just created and is owned here.
            let owned = unsafe { OwnedFd::from_raw_fd(lfd) };
            // SAFETY: sockaddr_vm is POD.
            let mut addr: libc::sockaddr_vm = unsafe { std::mem::zeroed() };
            addr.svm_family = AF_VSOCK as libc::sa_family_t;
            addr.svm_cid = VMADDR_CID_ANY;
            addr.svm_port = VMADDR_PORT_ANY;
            let mut len = std::mem::size_of::<libc::sockaddr_vm>() as libc::socklen_t;
            // SAFETY: valid fd and sockaddr_vm of the stated length.
            let ok = unsafe {
                libc::bind(
                    lfd,
                    &addr as *const libc::sockaddr_vm as *const libc::sockaddr,
                    len,
                ) == 0
                    && libc::listen(lfd, 1) == 0
                    && libc::getsockname(
                        lfd,
                        &mut addr as *mut libc::sockaddr_vm as *mut libc::sockaddr,
                        &mut len,
                    ) == 0
            };
            if ok {
                Ok((owned, addr.svm_port))
            } else {
                Err(io::Error::last_os_error())
            }
        };
        let (lfd, port) = match listener {
            Ok(l) => l,
            Err(e) => {
                eprintln!("AF_VSOCK listener unavailable ({e}); checking connect fails cleanly");
                let r = tokio::time::timeout(
                    Duration::from_secs(10),
                    vsock::connect(VMADDR_CID_LOCAL, 9, 1 << 20),
                )
                .await
                .expect("vsock connect must not hang");
                let err = r.expect_err("connect without vsock must fail");
                eprintln!(
                    "vsock::connect error: {err} (errno {:?})",
                    err.raw_os_error()
                );
                return;
            }
        };
        let server = std::thread::spawn(move || {
            use std::io::{Read, Write};
            // SAFETY: valid listening fd; peer address not needed.
            let cfd = unsafe {
                libc::accept(lfd.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut())
            };
            assert!(cfd >= 0, "accept: {}", io::Error::last_os_error());
            // SAFETY: cfd was just returned by accept and is owned here.
            let mut s = unsafe { std::fs::File::from_raw_fd(cfd) };
            let mut buf = [0u8; 5];
            s.read_exact(&mut buf).unwrap();
            assert_eq!(&buf, b"hello");
            s.write_all(b"world").unwrap();
        });
        let mut c = tokio::time::timeout(
            Duration::from_secs(10),
            vsock::connect(VMADDR_CID_LOCAL, port, 1 << 20),
        )
        .await
        .expect("vsock connect timed out")
        .expect("vsock loopback connect");
        tokio::time::timeout(Duration::from_secs(5), c.write_all(b"hello"))
            .await
            .unwrap()
            .unwrap();
        let mut buf = [0u8; 5];
        tokio::time::timeout(Duration::from_secs(5), c.read_exact(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&buf, b"world");
        server.join().unwrap();
    }

    #[tokio::test]
    async fn fd_stream_connect_refused() {
        let dir = tempfile::tempdir().unwrap();
        let err = connect_unix(&dir.path().join("missing.sock"))
            .await
            .unwrap_err();
        assert!(
            matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ),
            "{err:?}"
        );
    }
}
