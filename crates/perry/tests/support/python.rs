use std::process::Command;

/// Python 3. On Windows the name `python3` can be the empty alias of the Store.
pub fn command() -> Command {
    Command::new(if cfg!(windows) { "python" } else { "python3" })
}
