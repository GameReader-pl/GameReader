use windows::Win32::Foundation::{S_FALSE, S_OK};
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
};

#[test]
fn endpoint_sweeps_balance_com_on_a_fresh_thread() {
    std::thread::spawn(|| {
        // A missing audio endpoint is fine. COM must also be balanced on errors.
        let _ = super::visit_default_sessions(&mut |_| Ok(()));
        let _ = super::visit_all_sessions(&mut |_| Ok(()));
        // SAFETY: probe the current thread and balance the successful probe.
        unsafe {
            let result = CoInitializeEx(None, COINIT_MULTITHREADED);
            if result.is_ok() {
                CoUninitialize();
            }
            assert_eq!(result, S_OK);
        }
    })
    .join()
    .unwrap();
}

#[test]
fn endpoint_sweeps_preserve_the_callers_apartment() {
    for mode in [COINIT_MULTITHREADED, COINIT_APARTMENTTHREADED] {
        std::thread::spawn(move || {
            // SAFETY: all COM calls and matching releases stay on this fresh thread.
            unsafe {
                assert_eq!(CoInitializeEx(None, mode), S_OK);
                let _ = super::visit_default_sessions(&mut |_| Ok(()));
                let _ = super::visit_all_sessions(&mut |_| Ok(()));
                assert_eq!(CoInitializeEx(None, mode), S_FALSE);
                CoUninitialize();
                CoUninitialize();
                let result = CoInitializeEx(None, mode);
                if result.is_ok() {
                    CoUninitialize();
                }
                assert_eq!(result, S_OK);
            }
        })
        .join()
        .unwrap();
    }
}
