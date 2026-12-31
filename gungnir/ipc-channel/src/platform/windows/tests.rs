use crate::platform::windows::{
    dup_handle, peers, MessageHeader, MessageReader, OutOfBandMessage, WinHandle,
};
use crate::ipc::{self, IpcOneShotServer, IpcReceiver, IpcSender};
use crate::platform::OsIpcSharedMemory;
use windows::core::HRESULT;
use windows::Win32::Foundation::{
    CloseHandle, CompareObjectHandles, ERROR_INVALID_HANDLE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::System::Memory::{CreateFileMappingA, PAGE_READWRITE};
use windows::Win32::System::Threading::CreateEventA;

fn other_name_of_this_process() -> u32 {
    std::process::id() + 1
}

fn event() -> WinHandle {
    WinHandle::new(unsafe { CreateEventA(None, false, false, None) }.unwrap())
}

fn alone(name: &str, test: fn()) {
    const ALONE: &str = "IPC_CHANNEL_TEST_ALONE";
    if std::env::var(ALONE).is_ok_and(|alone| alone == name) {
        return test();
    }
    let path = format!("platform::windows::tests::{name}");
    let done = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &path])
        .env(ALONE, name)
        .output()
        .unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
}

fn message(data: &[u8], oob: Option<&OutOfBandMessage>) -> Vec<u8> {
    let oob = oob.map_or_else(Vec::new, |oob| postcard::to_stdvec(oob).unwrap());
    let header = MessageHeader {
        data_len: data.len() as u32,
        oob_len: oob.len() as u32,
    };
    [&header.data_len.to_ne_bytes()[..], &header.oob_len.to_ne_bytes(), data, &oob].concat()
}

fn first_to_arrive(messages: &[Vec<u8>]) -> Option<Vec<u8>> {
    let mut reader = MessageReader::new(WinHandle::invalid());
    reader.read_buf = messages.concat();
    reader.get_message().unwrap().map(|message| message.data)
}

#[test]
fn test_recover_handles_empty() {
    let target_process_id = std::process::id();
    let mut oob = OutOfBandMessage::new(target_process_id);
    assert!(oob.recover_handles().is_ok());
}

#[test]
fn test_recover_handles_empty_channel_handles() {
    let mut oob = OutOfBandMessage {
        target_process_id: std::process::id(),
        seal: 0,
        channel_handles: vec![],
        shmem_handles: vec![],
        big_data_receiver_handle: None,
    };

    let result = oob.recover_handles();

    assert!(result.is_ok());
    assert_eq!(oob.channel_handles.len(), 0);
}

#[test]
fn test_recover_handles_empty_shmem_handles() {
    let mut oob = OutOfBandMessage {
        target_process_id: std::process::id(),
        seal: 0,
        channel_handles: vec![],
        shmem_handles: vec![],
        big_data_receiver_handle: None,
    };

    let result = oob.recover_handles();

    assert!(result.is_ok());
    assert!(oob.shmem_handles.is_empty());
}

#[test]
fn test_recover_handles_fails_with_arbitrary_process_id() {
    let mut oob = OutOfBandMessage {
        target_process_id: 0, // Use 0 as an invalid process ID
        seal: 0,
        channel_handles: vec![],
        shmem_handles: vec![],
        big_data_receiver_handle: None,
    };

    let result = oob.recover_handles();

    assert!(result.is_err());
    // The exact error code might vary, but it should be an error
    assert!(result.unwrap_err().code() != HRESULT(0i32));
}

#[test]
fn test_recover_handles_fails_with_invalid_handles() {
    let handles: Vec<isize> = vec![0x7fff_fff0, 0x7fff_fff4, 0x7fff_fff8];

    let mut oob = OutOfBandMessage {
        target_process_id: other_name_of_this_process(),
        seal: 0,
        channel_handles: handles.clone(),
        shmem_handles: vec![],
        big_data_receiver_handle: None,
    };

    // Now try to recover the handles
    let result = oob.recover_handles();

    // The recovery should fail because the handles are now invalid
    assert!(result.is_err());

    // Check that the error is of the expected type
    match result.unwrap_err() {
        err if err.code() == ERROR_INVALID_HANDLE.to_hresult() => {},
        err => panic!("Unexpected error: {:?}", err),
    }

    // Verify that the channel handles in oob are still the same (invalid) handles
    assert_eq!(oob.channel_handles, handles);
}

#[test]
fn test_recover_handles_large_number_of_handles() {
    let mut oob = OutOfBandMessage {
        target_process_id: other_name_of_this_process(),
        seal: 0,
        channel_handles: Vec::new(),
        shmem_handles: Vec::new(),
        big_data_receiver_handle: None,
    };

    const NUM_HANDLES: usize = 1000;

    // Create a large number of dummy event handles
    for _ in 0..NUM_HANDLES {
        let event =
            unsafe { CreateEventA(None, false, false, None) }.expect("Failed to create event");
        oob.channel_handles.push(event.0 as isize);
    }

    // Add some dummy shared memory handles
    for _ in 0..NUM_HANDLES {
        let mapping = unsafe {
            CreateFileMappingA(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, 4096, None)
        }
        .expect("Failed to create file mapping");
        oob.shmem_handles.push((mapping.0 as isize, 4096));
    }

    // Add a dummy big data receiver handle
    let big_data_event =
        unsafe { CreateEventA(None, false, false, None) }.expect("Failed to create big data event");
    oob.big_data_receiver_handle = Some((big_data_event.0 as isize, 8192));

    // Call recover_handles
    oob.recover_handles().expect("Failed to recover handles");

    // Verify that all handles were duplicated correctly
    for handle in &oob.channel_handles {
        assert_ne!(*handle, INVALID_HANDLE_VALUE.0 as isize);
        assert!(unsafe { CloseHandle(HANDLE(*handle as _)) }.is_ok());
    }

    for (handle, _) in &oob.shmem_handles {
        assert_ne!(*handle, INVALID_HANDLE_VALUE.0 as isize);
        assert!(unsafe { CloseHandle(HANDLE(*handle as _)) }.is_ok());
    }

    if let Some((handle, _)) = oob.big_data_receiver_handle {
        assert_ne!(handle, INVALID_HANDLE_VALUE.0 as isize);
        assert!(unsafe { CloseHandle(HANDLE(handle as _)) }.is_ok());
    }

    assert_eq!(oob.channel_handles.len(), NUM_HANDLES);
    assert_eq!(oob.shmem_handles.len(), NUM_HANDLES);
    assert!(oob.big_data_receiver_handle.is_some());
}

#[test]
fn test_recover_handles_invalid_process() {
    let mut oob = OutOfBandMessage::new(0); // Invalid process ID
    oob.channel_handles.push(1); // Dummy handle

    assert!(oob.recover_handles().is_err());
}

#[test]
fn handles_that_were_put_here_are_used_as_they_are() {
    let mut oob = OutOfBandMessage::new(std::process::id());
    oob.channel_handles.push(1111);
    oob.shmem_handles.push((2222, 1024));
    oob.big_data_receiver_handle = Some((3333, 2048));

    assert!(oob.recover_handles().is_ok());
    assert_eq!(oob.channel_handles, [1111]);
    assert_eq!(oob.shmem_handles, [(2222, 1024)]);
    assert_eq!(oob.big_data_receiver_handle, Some((3333, 2048)));
}

#[test]
fn handles_that_lie_elsewhere_are_moved_here() {
    let kept = [event(), event(), event()];
    let [end, region, big] =
        [0, 1, 2].map(|index| dup_handle(&kept[index]).unwrap().take_raw().0 as isize);
    let mut oob = OutOfBandMessage::new(other_name_of_this_process());
    oob.channel_handles.push(end);
    oob.shmem_handles.push((region, 1024));
    oob.big_data_receiver_handle = Some((big, 2048));

    assert!(oob.recover_handles().is_ok());
    let moved = [
        oob.channel_handles[0],
        oob.shmem_handles[0].0,
        oob.big_data_receiver_handle.unwrap().0,
    ];
    for ((kept, moved), old) in kept.iter().zip(moved).zip([end, region, big]) {
        let same = |handle: isize| {
            unsafe { CompareObjectHandles(kept.as_raw(), HANDLE(handle as _)) }.as_bool()
        };
        assert!(same(moved));
        assert!(old == moved || !same(old));
        drop(WinHandle::new(HANDLE(moved as _)));
    }
}

#[test]
fn shared_memory_that_is_shorter_than_claimed_is_refused() {
    let memory = OsIpcSharedMemory::new(4096).unwrap();
    let handle = || dup_handle(&memory.handle).unwrap();
    assert!(OsIpcSharedMemory::from_handle(handle(), 4096).is_ok());
    assert!(OsIpcSharedMemory::from_handle(handle(), 4097).is_err());
    assert!(OsIpcSharedMemory::from_handle(handle(), usize::MAX).is_err());
}

#[test]
fn a_message_that_cannot_be_opened_does_not_hold_up_the_next_one() {
    let mut lost = OutOfBandMessage::new(0);
    lost.channel_handles.push(1);
    let mut nonsense = message(b"nonsense", None);
    nonsense[4] = 1;
    nonsense.push(0xff);

    let messages = [message(b"lost", Some(&lost)), nonsense, message(b"next", None)];
    assert_eq!(first_to_arrive(&messages).unwrap(), b"next");
}

#[test]
fn forged_places_of_handles_are_refused() {
    alone("forged_places_of_handles_are_refused", || {
        let mut child = crate::test::spawn_server("none", &[]);
        let pid = child.id();
        peers::add(child_handle(&child));

        let mut forged = OutOfBandMessage::new(std::process::id());
        forged.channel_handles.push(event().take_raw().0 as isize);
        forged.seal ^= 1;
        let mut foreign = OutOfBandMessage::new(other_name_of_this_process());
        foreign.channel_handles.push(event().take_raw().0 as isize);
        let messages = [message(b"a", Some(&forged)), message(b"b", Some(&foreign))];
        assert!(first_to_arrive(&messages).is_none());

        let mut honest = OutOfBandMessage::new(std::process::id());
        honest.channel_handles.push(event().take_raw().0 as isize);
        assert_eq!(first_to_arrive(&[message(b"c", Some(&honest))]).unwrap(), b"c");

        child.wait().unwrap();
        peers::remove(pid);
        let mut late = OutOfBandMessage::new(pid);
        late.channel_handles.push(4);
        assert!(first_to_arrive(&[message(b"d", Some(&late))]).is_none());
    });
}

fn child_handle(child: &std::process::Child) -> std::os::windows::io::OwnedHandle {
    use std::os::windows::io::AsHandle;
    child.as_handle().try_clone_to_owned().unwrap()
}

#[test]
fn handles_follow_a_receiver_that_was_moved_to_a_peer() {
    const NAME: &str = "handles_follow_a_receiver_that_was_moved_to_a_peer";
    const TOKEN: &str = "IPC_CHANNEL_TEST_TOKEN";
    type Inner = IpcReceiver<IpcSender<String>>;

    if let Ok(token) = std::env::var(TOKEN) {
        let (sender, receiver) = ipc::channel::<Inner>().unwrap();
        IpcSender::<IpcSender<Inner>>::connect(token).unwrap().send(sender).unwrap();
        let moved = receiver.recv().unwrap();
        return moved.recv().unwrap().send("here".to_owned()).unwrap();
    }
    alone(NAME, || {
        let (server, token) = IpcOneShotServer::<IpcSender<Inner>>::new().unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("platform::windows::tests::{NAME}")])
            .env(TOKEN, token)
            .spawn()
            .unwrap();
        let (_server, to_child) = server.accept().unwrap();
        peers::add(child_handle(&child));

        let (sender, receiver) = ipc::channel().unwrap();
        to_child.send(receiver).unwrap();
        let (answer, answers) = ipc::channel().unwrap();
        sender.send(answer).unwrap();
        assert_eq!(answers.recv().unwrap(), "here");
        assert!(child.wait().unwrap().success());
    });
}
