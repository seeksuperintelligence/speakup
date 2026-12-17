//! Starting with the Mac, through SMAppService. Only works for the real app in a bundle.

use anyhow::{Result, anyhow};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::msg_send;
use objc2_foundation::NSError;

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

/// SMAppServiceStatus
const ENABLED: isize = 1;
const NEEDS_APPROVAL: isize = 2;

fn service() -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"SMAppService")?;
    unsafe { msg_send![class, mainAppService] }
}

fn status(service: &AnyObject) -> isize {
    unsafe { msg_send![service, status] }
}

pub fn is_on() -> bool {
    service().is_some_and(|service| status(&service) == ENABLED)
}

pub fn set(on: bool) -> Result<()> {
    let service = service().ok_or_else(|| anyhow!("This Mac cannot open SpeakUp at login."))?;
    if on == (status(&service) == ENABLED) {
        return Ok(());
    }
    let mut error: Option<Retained<NSError>> = None;
    let done: Bool = unsafe {
        if on { msg_send![&*service, registerAndReturnError: &mut error] } else { msg_send![&*service, unregisterAndReturnError: &mut error] }
    };
    if on && status(&service) == NEEDS_APPROVAL {
        return Err(anyhow!("Turn on SpeakUp in System Settings, General, Login Items."));
    }
    if done.as_bool() {
        return Ok(());
    }
    if let Some(error) = error {
        log::warn!("login item: {}", error.localizedDescription());
    }
    Err(anyhow!("macOS did not accept the change. You can change it in System Settings, General, Login Items."))
}

#[cfg(test)]
mod tests {
    /// Only asks. A test must not add itself to the user's login items.
    #[test]
    fn a_test_is_no_login_item() {
        assert!(!super::is_on());
    }
}
