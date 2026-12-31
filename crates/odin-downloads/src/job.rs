use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ureq::Agent;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Turn {
    Go,
    Waited,
    Stop,
}

#[derive(Default)]
struct Orders {
    held: bool,
    stopped: bool,
    choice: Option<PathBuf>,
    agent: Option<Agent>,
}

#[derive(Default)]
pub(crate) struct Job {
    orders: Mutex<Orders>,
    changed: Condvar,
}

impl Job {
    fn orders(&self) -> MutexGuard<'_, Orders> {
        self.orders.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, orders: MutexGuard<'a, Orders>, more: impl Fn(&Orders) -> bool) -> MutexGuard<'a, Orders> {
        self.changed.wait_while(orders, |orders| !orders.stopped && more(orders)).unwrap_or_else(PoisonError::into_inner)
    }

    pub fn hold(&self, held: bool) {
        self.orders().held = held;
        self.changed.notify_all();
    }

    pub fn stop(&self) {
        let agent = {
            let mut orders = self.orders();
            orders.stopped = true;
            orders.agent.take()
        };
        self.changed.notify_all();
        if let Some(agent) = agent {
            agent.shutdown();
        }
    }

    pub fn choose(&self, path: PathBuf) {
        self.orders().choice = Some(path);
        self.changed.notify_all();
    }

    pub fn is_stopped(&self) -> bool {
        self.orders().stopped
    }

    pub fn turn(&self) -> Turn {
        let orders = self.orders();
        let waited = orders.held;
        match self.wait(orders, |orders| orders.held).stopped {
            true => Turn::Stop,
            false if waited => Turn::Waited,
            false => Turn::Go,
        }
    }

    pub fn choice(&self) -> Option<PathBuf> {
        let mut orders = self.wait(self.orders(), |orders| orders.choice.is_none());
        orders.choice.take().filter(|_| !orders.stopped)
    }

    pub fn rest(&self, time: Duration) -> bool {
        let waited = self.changed.wait_timeout_while(self.orders(), time, |orders| !orders.stopped);
        !waited.unwrap_or_else(PoisonError::into_inner).0.stopped
    }

    pub fn attach(&self, agent: &Agent) -> bool {
        let mut orders = self.orders();
        if !orders.stopped {
            orders.agent = Some(agent.clone());
        }
        !orders.stopped
    }
}
