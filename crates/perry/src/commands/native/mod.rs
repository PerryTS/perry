//! `perry native` — tooling for native-bindings packages.
//!
//! Phase 3 of the native package ecosystem (issue #466). The
//! commands here drop the barrier to writing a wrapper from
//! "hours of archaeology" to "minutes of `init`+`validate`".

use clap::{Args, Subcommand};

mod init;
mod list;
mod validate;

#[derive(Args, Debug)]
pub struct NativeArgs {
    #[command(subcommand)]
    pub command: NativeCommand,
}

#[derive(Subcommand, Debug)]
pub enum NativeCommand {
    /// Create a package
    Init(init::InitArgs),

    /// Build a package and check that its functions exist
    Validate(validate::ValidateArgs),

    /// List the packages that come with Perry
    List(list::ListArgs),
}

pub fn run(args: NativeArgs, format: crate::OutputFormat, use_color: bool) -> anyhow::Result<()> {
    match args.command {
        NativeCommand::Init(a) => init::run(a, format, use_color),
        NativeCommand::Validate(a) => validate::run(a, format, use_color),
        NativeCommand::List(a) => list::run(a, format, use_color),
    }
}
