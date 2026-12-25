//! Keeping the Mac awake while a game runs (`NSProcessInfo`'s activities): the screen and the
//! machine do not sleep for want of input, and the system does not slow the program down
//! ("App Nap") while its window is covered, which would hold up everybody in a network game.

use crate::macos::{Id, Sel, class, objc_msgSend, pooled, send, string};

/// `NSActivityUserInitiated` (with the idle system sleep off), `NSActivityLatencyCritical` (no
/// timers put together) and `NSActivityIdleDisplaySleepDisabled`.
const OPTIONS: u64 = 0x00ff_ffff | 0xff_0000_0000 | 1 << 40;
const _: () = assert!(OPTIONS & 1 << 20 != 0, "the system stays awake too");

/// An activity under way, ended when dropped.
#[derive(Debug)]
pub(crate) struct Activity {
    token: Id,
}

impl Activity {
    /// Starts one; none when the system gives no token.
    pub(crate) fn begin() -> Option<Activity> {
        let token = pooled(|| {
            let process = send!(class(b"NSProcessInfo\0"), b"processInfo\0"; Id);
            assert!(!process.is_null(), "Foundation has the process");
            let token = send!(process, b"beginActivityWithOptions:reason:\0",
                OPTIONS => u64, string("A game is being played") => Id; Id);
            // The token is autoreleased; it is kept until the activity ends.
            if token.is_null() { token } else { send!(token, b"retain\0"; Id) }
        });
        (!token.is_null()).then_some(Activity { token })
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        assert!(!self.token.is_null(), "an activity to end");
        pooled(|| {
            let process = send!(class(b"NSProcessInfo\0"), b"processInfo\0"; Id);
            assert!(!process.is_null(), "Foundation has the process");
            send!(process, b"endActivity:\0", self.token => Id; ());
            send!(self.token, b"release\0"; ());
        });
    }
}

#[cfg(test)]
mod tests {
    /// While an activity runs the system lists this process as keeping the display on
    /// (`pmset -g assertions`), and no longer once it has ended.
    #[test]
    fn an_activity_keeps_the_display_on_until_it_ends() {
        let listed = || {
            let mut asked = std::process::Command::new("/usr/bin/pmset");
            asked.args(["-g", "assertions"]);
            let output = asked.output().expect("pmset runs");
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            let own = format!("pid {}(", std::process::id());
            text.lines().any(|l| l.contains(&own) && l.contains("PreventUserIdleDisplaySleep"))
        };
        assert!(!listed(), "nothing before");
        let activity = super::Activity::begin().expect("the system gives a token");
        assert!(listed(), "kept on");
        drop(activity);
        assert!(!listed(), "and let go");
    }
}
