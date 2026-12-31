/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::process::{Child, ExitStatus};

use crossbeam_channel::{Receiver, Select};
use log::{debug, warn};
use profile_traits::mem::{ProfilerChan, ProfilerMsg};
use servo_base::generic_channel::SendError;
use servo_base::id::ScriptEventLoopId;

pub enum Process {
    #[cfg(windows)]
    Contained(crate::container::Contained),
    Unsandboxed(Child),
    Sandboxed(u32),
}

impl Process {
    fn pid(&self) -> u32 {
        match self {
            #[cfg(windows)]
            Self::Contained(contained) => contained.pid(),
            Self::Unsandboxed(child) => child.id(),
            Self::Sandboxed(pid) => *pid,
        }
    }

    fn wait(&mut self) -> Option<ExitStatus> {
        match self {
            #[cfg(windows)]
            Self::Contained(contained) => contained.wait().ok(),
            Self::Unsandboxed(child) => child.wait().ok(),
            Self::Sandboxed(_pid) => {
                // TODO: use nix::waitpid() on supported platforms.
                warn!("wait() is not yet implemented for sandboxed processes.");
                None
            },
        }
    }
}

type ProcessReceiver = Receiver<Result<(), SendError>>;

pub(crate) struct ProcessManager {
    processes: Vec<(Process, ProcessReceiver, Option<ScriptEventLoopId>)>,
    mem_profiler_chan: ProfilerChan,
}

impl ProcessManager {
    pub fn new(mem_profiler_chan: ProfilerChan) -> Self {
        Self {
            processes: vec![],
            mem_profiler_chan,
        }
    }

    pub fn add(
        &mut self,
        receiver: ProcessReceiver,
        process: Process,
        event_loop_id: Option<ScriptEventLoopId>,
    ) {
        debug!("Adding process pid={}", process.pid());
        self.processes.push((process, receiver, event_loop_id));
    }

    /// The processes that run pages, each with the event loop inside it.
    pub fn homes(&self) -> impl Iterator<Item = (u32, ScriptEventLoopId)> + '_ {
        self.processes
            .iter()
            .filter_map(|(process, _, event_loop_id)| Some((process.pid(), (*event_loop_id)?)))
    }

    pub fn register<'a>(&'a self, select: &mut Select<'a>) {
        for (_, receiver, _) in &self.processes {
            select.recv(receiver);
        }
    }

    pub fn receiver_at(&self, index: usize) -> &ProcessReceiver {
        let (_, receiver, _) = &self.processes[index];
        receiver
    }

    /// Forget a process that has ended. If it did not end by itself in good order, this returns the
    /// event loop that was lost with it and how the process ended.
    #[servo_tracing::instrument(skip_all)]
    pub fn remove(&mut self, index: usize) -> Option<(ScriptEventLoopId, ExitStatus)> {
        let (mut process, _, event_loop_id) = self.processes.swap_remove(index);
        debug!("Removing process pid={}", process.pid());
        // Unregister this process system memory profiler
        self.mem_profiler_chan
            .send(ProfilerMsg::UnregisterReporter(format!(
                "system-content-{}",
                process.pid()
            )));
        let status = process.wait()?;
        event_loop_id
            .filter(|_| !status.success())
            .map(|event_loop_id| (event_loop_id, status))
    }
}
