use std::fs::File;
use std::io::BufReader;
use std::os::windows::io::FromRawHandle;
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

use cef::*;
use odin_link::{News, Order};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};

use crate::pages;

static MOUTH: OnceLock<Sender<News>> = OnceLock::new();

pub fn take() -> Option<(File, File)> {
    unsafe {
        let orders = GetStdHandle(STD_INPUT_HANDLE).ok().filter(|handle| !handle.is_invalid() && !handle.0.is_null())?;
        let news = GetStdHandle(STD_OUTPUT_HANDLE).ok().filter(|handle| !handle.is_invalid() && !handle.0.is_null())?;
        for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let _ = SetStdHandle(which, HANDLE::default());
        }
        use windows::Win32::Foundation::{HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
        for handle in [orders, news] {
            let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
        }
        Some((File::from_raw_handle(orders.0), File::from_raw_handle(news.0)))
    }
}

pub fn speak(mut news: File) {
    let (sender, receiver) = channel::<News>();
    let _ = MOUTH.set(sender);
    std::thread::spawn(move || {
        while let Ok(message) = receiver.recv() {
            if odin_link::write(&mut news, &message).is_err() {
                break;
            }
        }
    });
}

pub fn say(message: News) {
    if let Some(mouth) = MOUTH.get() {
        let _ = mouth.send(message);
    }
}

wrap_task! {
    struct Obey {
        order: Order,
    }

    impl Task {
        fn execute(&self) {
            pages::obey(self.order.clone());
        }
    }
}

pub fn listen(mut orders: BufReader<File>) {
    std::thread::spawn(move || {
        loop {
            let order = match odin_link::read::<Order>(&mut orders) {
                Ok(Some(order)) => order,
                Ok(None) => Order::Quit,
                Err(error) if error.kind() == std::io::ErrorKind::InvalidData => continue,
                Err(_) => Order::Quit,
            };
            let last = matches!(order, Order::Quit);
            let mut task = Obey::new(order);
            post_task(ThreadId::UI, Some(&mut task));
            if last {
                break;
            }
        }
    });
}
