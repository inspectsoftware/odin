use std::io::{Error, ErrorKind, Result};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

fn run(data: &[u8], call: impl FnOnce(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> i32) -> Result<Vec<u8>> {
    let size = u32::try_from(data.len()).map_err(|_| ErrorKind::FileTooLarge)?;
    let input = CRYPT_INTEGER_BLOB { cbData: size, pbData: data.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB::default();
    if call(&input, &mut output) == 0 {
        return Err(Error::last_os_error());
    }
    if output.pbData.is_null() {
        return Ok(Vec::new());
    }
    unsafe {
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
    use std::ptr::null;
    run(data, |input, output| unsafe { CryptProtectData(input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, output) })
}

pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    run(data, |input, output| unsafe { CryptUnprotectData(input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, output) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_comes_back_and_a_damaged_one_is_refused() {
        let secret = "Huginn и Muninn".as_bytes();
        let mut hidden = protect(secret).unwrap();
        assert!(!hidden.windows(6).any(|part| part == b"Huginn"));
        assert_eq!(unprotect(&hidden).unwrap(), secret);
        let last = hidden.len() - 1;
        hidden[last] ^= 1;
        assert!(unprotect(&hidden).is_err());
        assert!(unprotect(&[]).is_err() && unprotect(b"nonsense").is_err());
    }
}
