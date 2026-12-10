//! A scripted [`CommandRunner`] for tests (here and in downstream crates).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use macbox_core::{Error, Result};

use crate::runner::{CommandOutput, CommandRunner};

/// One recorded [`CommandRunner::run`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockCall {
    /// The argv that would have been executed.
    pub argv: Vec<String>,
    /// Bytes passed on stdin, if any.
    pub stdin: Option<Vec<u8>>,
    /// Timeout the caller asked for.
    pub timeout: Duration,
}

#[derive(Debug, Default)]
struct State {
    responses: VecDeque<Result<CommandOutput>>,
    calls: Vec<MockCall>,
    uploads: Vec<(PathBuf, String)>,
}

/// Replays queued responses in FIFO order and records every call. When the queue is empty
/// it answers with a successful empty output. Clones share state, so keep a clone to inspect
/// calls after handing a boxed one to the backend.
#[derive(Debug, Clone, Default)]
pub struct MockRunner {
    state: Arc<Mutex<State>>,
    shares_fs: bool,
}

impl MockRunner {
    /// An empty mock (no queued responses, does not share the filesystem).
    pub fn new() -> Self {
        Self::default()
    }

    /// Make [`CommandRunner::shares_filesystem`] return `v` (simulates [`crate::LocalRunner`]).
    pub fn sharing_filesystem(mut self, v: bool) -> Self {
        self.shares_fs = v;
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // A poisoned mutex only means a test thread panicked; the data is still usable.
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Queue a response for the next `run` call.
    pub fn push(&self, out: CommandOutput) -> &Self {
        self.lock().responses.push_back(Ok(out));
        self
    }

    /// Queue an error (e.g. a timeout) for the next `run` call.
    pub fn push_err(&self, err: Error) -> &Self {
        self.lock().responses.push_back(Err(err));
        self
    }

    /// All `run` calls so far.
    pub fn calls(&self) -> Vec<MockCall> {
        self.lock().calls.clone()
    }

    /// Just the argv of every `run` call so far.
    pub fn argvs(&self) -> Vec<Vec<String>> {
        self.lock().calls.iter().map(|c| c.argv.clone()).collect()
    }

    /// All `(local, remote)` uploads so far.
    pub fn uploads(&self) -> Vec<(PathBuf, String)> {
        self.lock().uploads.clone()
    }

    /// Number of queued responses not yet consumed.
    pub fn pending(&self) -> usize {
        self.lock().responses.len()
    }
}

#[async_trait]
impl CommandRunner for MockRunner {
    async fn run(
        &self,
        argv: &[String],
        stdin: Option<Vec<u8>>,
        timeout: Duration,
    ) -> Result<CommandOutput> {
        let mut st = self.lock();
        st.calls.push(MockCall {
            argv: argv.to_vec(),
            stdin,
            timeout,
        });
        st.responses
            .pop_front()
            .unwrap_or_else(|| Ok(CommandOutput::ok(Vec::new())))
    }

    async fn upload(&self, local: &Path, remote: &str) -> Result<()> {
        self.lock()
            .uploads
            .push((local.to_path_buf(), remote.to_string()));
        Ok(())
    }

    fn shares_filesystem(&self) -> bool {
        self.shares_fs
    }
}
