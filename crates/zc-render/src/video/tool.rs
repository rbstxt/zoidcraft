//! Starting FFmpeg and the other command line tools.

use std::ffi::OsStr;
use std::process::Command;

/// A command that opens no console window. The app is a window program, so Windows would
/// otherwise show a black console for every tool it starts.
#[must_use]
pub fn tool_command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut, reason = "only changed on Windows")]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
