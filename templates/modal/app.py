"""macbox on Modal: create a sandbox from the macbox image and run a command in it.

Usage (Modal client installed and authenticated: ``pip install modal && modal setup``)::

    # use the published image (fast; recommended)
    MACBOX_IMAGE=ghcr.io/<owner>/<repo>:v0.1.0 python templates/modal/app.py -- macbox doctor

    # or build docker/Dockerfile from this repository on Modal (slow: compiles macbox from source)
    python templates/modal/app.py --from-source -- macbox --version

    # probe whether vphone could run in this sandbox (see templates/README.md)
    MACBOX_IMAGE=... python templates/modal/app.py --runtime vm --cpu 8 --memory-mib 32768 \
        -- macbox-probe-vphone --json

    # Darling (macOS userland; mac-cc output, `macbox --backend darling`) needs overlay mounts
    # and namespaces, which gVisor most likely refuses: use the VM runtime for it (UNVERIFIED)
    MACBOX_IMAGE=... python templates/modal/app.py --runtime vm -- bash -lc \
        'darling shell sw_vers && macbox --backend darling boot && macbox --backend darling shutdown'

The image is the one production image built from docker/Dockerfile (macbox, Darling, Xvfb,
clang-18/lld + mac-cc/mac-bundle, xtool, rcodesign, Node), linux/amd64 for Darling.

Resource model (docs/research/sandbox-templates.md, "Modal format" / "Modal limits"):

* ``cpu`` is in physical cores (1 core = 2 vCPU); max 64 cores for CPU-only sandboxes.
* ``memory`` is MiB; max 336 GiB. Defaults are a tiny 0.125 core / 128 MiB request, so always
  pass explicit values.
* ``timeout`` defaults to 5 min, max 24 h.
* ``runtime``: ``"gvisor"`` (default runtime) or ``"vm"`` (microVM with its own kernel). vphone
  can only possibly work on ``"vm"``: gVisor has no AF_VSOCK and no /dev/vhost-vsock or KVM.

Not executed against Modal by the macbox authors; check the Modal docs for your client version.
"""

from __future__ import annotations

import argparse
import os
import pathlib
import sys

APP_NAME = "macbox"
REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]

# Defaults sized for builds (swift build / xtool / cargo): 4 cores (8 vCPU), 16 GiB.
DEFAULT_CPU = 4.0
DEFAULT_MEMORY_MIB = 16384
DEFAULT_TIMEOUT_S = 3600
MAX_CPU = 64.0
MAX_MEMORY_MIB = 336 * 1024
MAX_TIMEOUT_S = 24 * 3600


def parse_args(argv: list[str]) -> argparse.Namespace:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--from-source", action="store_true",
                   help="build docker/Dockerfile from this repository instead of MACBOX_IMAGE")
    p.add_argument("--runtime", choices=["gvisor", "vm"], default="gvisor",
                   help="Modal sandbox runtime (vphone needs 'vm', and even then is unproven)")
    p.add_argument("--cpu", type=float, default=DEFAULT_CPU, help="physical cores (1 core = 2 vCPU)")
    p.add_argument("--memory-mib", type=int, default=DEFAULT_MEMORY_MIB)
    p.add_argument("--timeout", type=int, default=DEFAULT_TIMEOUT_S, help="sandbox lifetime, seconds")
    p.add_argument("command", nargs=argparse.REMAINDER,
                   help="command to run after '--' (default: macbox doctor)")
    a = p.parse_args(argv)
    if not 0 < a.cpu <= MAX_CPU:
        p.error(f"--cpu must be in (0, {MAX_CPU}]")
    if not 128 <= a.memory_mib <= MAX_MEMORY_MIB:
        p.error(f"--memory-mib must be in [128, {MAX_MEMORY_MIB}]")
    if not 1 <= a.timeout <= MAX_TIMEOUT_S:
        p.error(f"--timeout must be in [1, {MAX_TIMEOUT_S}]")
    cmd = a.command[1:] if a.command[:1] == ["--"] else a.command
    a.command = cmd or ["macbox", "doctor"]
    return a


def build_image(modal, from_source: bool):
    """The macbox image as a modal.Image. Never adds Apple files."""
    if from_source:
        return modal.Image.from_dockerfile(
            str(REPO_ROOT / "docker" / "Dockerfile"), context_dir=str(REPO_ROOT)
        )
    ref = os.environ.get("MACBOX_IMAGE", "").strip()
    if not ref:
        raise SystemExit("set MACBOX_IMAGE (e.g. ghcr.io/<owner>/<repo>:v0.1.0) or pass --from-source")
    return modal.Image.from_registry(ref)


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    try:
        import modal  # noqa: PLC0415 - optional dependency, imported after argument checks
    except ImportError:
        print("the 'modal' package is not installed: pip install modal", file=sys.stderr)
        return 2

    app = modal.App.lookup(APP_NAME, create_if_missing=True)
    image = build_image(modal, args.from_source)
    # cpu=(request, limit) and memory=(request, limit): request == limit gives predictable
    # build times; raise the limit to allow bursting.
    sb = modal.Sandbox.create(
        app=app,
        image=image,
        runtime=args.runtime,
        cpu=(args.cpu, args.cpu),
        memory=(args.memory_mib, args.memory_mib),
        timeout=args.timeout,
    )
    try:
        proc = sb.exec(*args.command)
        for line in proc.stdout:
            sys.stdout.write(line)
        err = proc.stderr.read()
        if err:
            sys.stderr.write(err)
        return proc.wait()
    finally:
        sb.terminate()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
