//! Reading a process's access token: who runs it, and with what rights.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows_sys::core::PWSTR;
use windows_sys::Win32::Foundation::{LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Open the token of process `pid` for querying.
pub fn open(pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: both handles are checked before an `OwnedHandle` takes ownership of them.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = OwnedHandle::from_raw_handle(process);

        let mut token: HANDLE = core::ptr::null_mut();
        if OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedHandle::from_raw_handle(token))
    }
}

/// The SID (`S-1-5-21-…`) of the account process `pid` runs as.
pub fn user_sid(pid: u32) -> io::Result<String> {
    let token = open(pid)?;
    let mut size: u32 = 0;
    // SAFETY: a null buffer of length 0 only asks for the required size.
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            core::ptr::null_mut(),
            0,
            &mut size,
        )
    };
    if size == 0 {
        return Err(io::Error::last_os_error());
    }
    // `u64` elements keep the buffer aligned for `TOKEN_USER`, which starts with a pointer.
    let mut buffer = vec![0u64; (size as usize).div_ceil(size_of::<u64>())];

    // SAFETY: `buffer` holds at least `size` writable, aligned bytes; on success it contains a
    // `TOKEN_USER` whose SID points into the same buffer, which outlives its use here. The
    // string is NUL-terminated and released with `LocalFree`, as the API requires.
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();

        let mut text: PWSTR = core::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let length = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(core::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(sid)
    }
}

#[cfg(test)]
mod tests {
    use super::user_sid;

    #[test]
    fn reads_the_account_of_our_own_process() {
        let sid = user_sid(std::process::id()).expect("own token is readable");
        assert!(sid.starts_with("S-1-"), "unexpected SID {sid}");
    }

    #[test]
    fn a_process_that_cannot_be_opened_is_an_error() {
        assert!(user_sid(0xFFFF_FFF0).is_err());
    }
}
