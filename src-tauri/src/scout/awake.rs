pub struct ScoutAwake {
    #[cfg(target_os = "macos")]
    token: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>,
}

// SAFETY: NSProcessInfo activity tokens are immutable Foundation objects and may move across threads.
unsafe impl Send for ScoutAwake {}
// SAFETY: ending the activity from another thread is the documented NSProcessInfo use.
unsafe impl Sync for ScoutAwake {}

pub fn keep_awake_for_scout() -> ScoutAwake {
    ScoutAwake {
        #[cfg(target_os = "macos")]
        token: begin_activity(),
    }
}

impl Drop for ScoutAwake {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        end_activity(&self.token);
    }
}

#[cfg(target_os = "macos")]
fn begin_activity() -> objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>> {
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
    let info = NSProcessInfo::processInfo();
    let reason = NSString::from_str("Scout session");
    info.beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, &reason)
}

#[cfg(target_os = "macos")]
fn end_activity(token: &objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>) {
    use objc2_foundation::NSProcessInfo;
    unsafe {
        // SAFETY: the token came from beginActivityWithOptions:reason: on this process.
        NSProcessInfo::processInfo().endActivity(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scout_activity_guard_starts_and_ends() {
        let guard = keep_awake_for_scout();
        drop(guard);
    }
}
