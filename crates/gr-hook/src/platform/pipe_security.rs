//! Who may open the hook pipe.
//!
//! The runtime connects from *inside the game*, with the game's rights. Windows' default pipe
//! permissions grant write access only to administrators, SYSTEM and the creator — and when
//! GameReader runs as administrator the creator is the Administrators group. A game started
//! normally is then refused, although injecting into it worked. So the game's own account is
//! granted access explicitly.

use std::io;

use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};

/// Create the pipe `name`, letting the account `client_sid` read and write it.
///
/// Write access to a pipe includes the right to add server instances to it, so the instance
/// limit is what stops another process of that account from answering the runtime in our place.
pub fn create_pipe(name: &str, client_sid: &str) -> io::Result<NamedPipeServer> {
    create_pipe_with(name, &descriptor_for(client_sid))
}

/// SYSTEM and administrators get full control, the game's account reads and writes. The
/// explicit medium integrity label guarantees an elevated host never makes the pipe unwritable
/// for a game that is not elevated.
fn descriptor_for(client_sid: &str) -> String {
    format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;FRFW;;;{client_sid})S:(ML;;NW;;;ME)")
}

fn create_pipe_with(name: &str, sddl: &str) -> io::Result<NamedPipeServer> {
    let descriptor = SecurityDescriptor::parse(sddl)?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    // SAFETY: `attributes` is fully initialised, and it and the descriptor it points to outlive
    // the call; Windows copies the descriptor into the new pipe.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(true)
            .max_instances(1)
            .create_with_security_attributes_raw(name, (&raw mut attributes).cast())
    }
}

/// An owned descriptor allocated by Windows.
struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl SecurityDescriptor {
    fn parse(sddl: &str) -> io::Result<Self> {
        let wide: Vec<u16> = sddl.encode_utf16().chain(core::iter::once(0)).collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = core::ptr::null_mut();
        // SAFETY: `wide` is NUL-terminated and outlives the call; the result is checked.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                core::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion above and freed exactly once.
        unsafe { LocalFree(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, ServerOptions};
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, HANDLE};
    use windows_sys::Win32::Security::{
        CreateRestrictedToken, CreateWellKnownSid, ImpersonateLoggedOnUser, RevertToSelf,
        SetTokenInformation, TokenIntegrityLevel, WinMediumLabelSid, LUA_TOKEN, SID_AND_ATTRIBUTES,
        TOKEN_ADJUST_DEFAULT, TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY,
    };
    use windows_sys::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    use super::{create_pipe, create_pipe_with};
    use crate::platform::token;

    /// What Windows applies by default to a pipe created by an elevated process.
    const ELEVATED_DEFAULT: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;WD)(A;;GR;;;AN)";

    fn unique_pipe(tag: &str) -> String {
        format!(
            r"\\.\pipe\gr_hook_security_test_{}_{tag}",
            std::process::id()
        )
    }

    /// Open `name` the way a game started without administrator rights would, whatever rights
    /// the test run itself has.
    fn open_as_normal_game(name: &str) -> io::Result<NamedPipeClient> {
        let token = normal_user_token();
        // SAFETY: the token is valid, and the thread reverts before anything else runs on it.
        unsafe {
            assert_ne!(
                ImpersonateLoggedOnUser(token.as_raw_handle()),
                0,
                "impersonate: {}",
                io::Error::last_os_error()
            );
            let client = ClientOptions::new().open(name);
            assert_ne!(RevertToSelf(), 0, "revert: {}", io::Error::last_os_error());
            client
        }
    }

    /// Our own token as UAC would filter it: administrators deny-only, medium integrity.
    fn normal_user_token() -> OwnedHandle {
        // SAFETY: every out-pointer is a live local, every result is checked, and both tokens
        // are owned as soon as they exist.
        unsafe {
            let mut own: HANDLE = core::ptr::null_mut();
            let access = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE | TOKEN_ADJUST_DEFAULT;
            let ok = OpenProcessToken(GetCurrentProcess(), access, &mut own);
            assert_ne!(ok, 0, "own token: {}", io::Error::last_os_error());
            let own = OwnedHandle::from_raw_handle(own);

            let mut filtered: HANDLE = core::ptr::null_mut();
            let ok = CreateRestrictedToken(
                own.as_raw_handle(),
                LUA_TOKEN,
                0,
                core::ptr::null(),
                0,
                core::ptr::null(),
                0,
                core::ptr::null(),
                &mut filtered,
            );
            assert_ne!(ok, 0, "filter token: {}", io::Error::last_os_error());
            let filtered = OwnedHandle::from_raw_handle(filtered);

            let mut medium = [0u32; 17];
            let mut size = size_of_val(&medium) as u32;
            let sid = medium.as_mut_ptr().cast();
            let ok = CreateWellKnownSid(WinMediumLabelSid, core::ptr::null_mut(), sid, &mut size);
            assert_ne!(ok, 0, "medium SID: {}", io::Error::last_os_error());
            let label = TOKEN_MANDATORY_LABEL {
                Label: SID_AND_ATTRIBUTES {
                    Sid: sid,
                    Attributes: SE_GROUP_INTEGRITY as u32,
                },
            };
            let ok = SetTokenInformation(
                filtered.as_raw_handle(),
                TokenIntegrityLevel,
                (&raw const label).cast(),
                size_of::<TOKEN_MANDATORY_LABEL>() as u32 + size,
            );
            assert_ne!(ok, 0, "set integrity: {}", io::Error::last_os_error());
            filtered
        }
    }

    /// The reported failure: GameReader as administrator, the game not. Pins that the default
    /// permissions are what refuses the game, so the test below proves something.
    #[tokio::test]
    async fn default_permissions_of_an_elevated_host_refuse_a_normal_game() {
        let name = unique_pipe("elevated_default");
        let _server = create_pipe_with(&name, ELEVATED_DEFAULT).expect("create server");

        let error = open_as_normal_game(&name).expect_err("the default permissions deny writing");
        assert_eq!(error.raw_os_error(), Some(ERROR_ACCESS_DENIED as i32));
    }

    #[tokio::test]
    async fn a_normal_game_can_open_the_hook_pipe() {
        let name = unique_pipe("granted");
        let sid = token::user_sid(std::process::id()).expect("own SID");
        let server = create_pipe(&name, &sid).expect("create server");

        let _client = open_as_normal_game(&name).expect("the game's account is granted access");
        server.connect().await.expect("accept");
    }

    /// The grant is for the game's account only, not for everyone.
    #[tokio::test]
    async fn another_account_is_still_refused() {
        let name = unique_pipe("other_account");
        // LocalService stands in for a game account that is not ours.
        let _server = create_pipe(&name, "S-1-5-19").expect("create server");

        let error = open_as_normal_game(&name).expect_err("our account was not granted");
        assert_eq!(error.raw_os_error(), Some(ERROR_ACCESS_DENIED as i32));
    }

    #[tokio::test]
    async fn no_other_process_can_add_a_server_to_the_pipe() {
        let name = unique_pipe("second_server");
        let sid = token::user_sid(std::process::id()).expect("own SID");
        let _server = create_pipe(&name, &sid).expect("create server");

        let error = ServerOptions::new()
            .create(&name)
            .expect_err("the host owns the only instance");
        assert_eq!(error.raw_os_error(), Some(ERROR_PIPE_BUSY as i32));
    }

    /// Windows can check either the first-instance flag or the instance limit first.
    #[tokio::test]
    async fn a_name_still_in_use_rejects_another_instance() {
        let name = unique_pipe("in_use");
        let sid = token::user_sid(std::process::id()).expect("own SID");
        let _previous = create_pipe(&name, &sid).expect("create server");

        let error = create_pipe(&name, &sid).expect_err("the name is taken");
        assert!(
            matches!(
                error.raw_os_error().map(|code| code as u32),
                Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)
            ),
            "{error}"
        );
    }

    #[tokio::test]
    async fn an_invalid_account_is_an_error() {
        assert!(create_pipe(&unique_pipe("invalid"), "not-a-sid").is_err());
    }
}
