use windows::Win32::System::Com::{COINIT, CoInitializeEx, CoUninitialize};

pub struct Com(bool);

impl Com {
    pub fn enter(model: COINIT) -> Self {
        Self(unsafe { CoInitializeEx(None, model) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}
