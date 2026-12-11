mod api;
mod cli;
mod gui;
mod mcp;
mod skill;

use clap::Parser;

fn main() {
    let cli = cli::Cli::parse();

    // A console-subsystem binary gets a console window when it is started from Explorer.
    // Detach from it when opening the window, so the GUI does not leave a terminal behind.
    // A shell that launched `cpman` keeps its own console; CLI and MCP modes never detach.
    #[cfg(windows)]
    if matches!(cli.command.as_ref(), None | Some(cli::Command::Ui)) {
        unsafe {
            windows_sys::Win32::System::Console::FreeConsole();
        }
    }

    match cli::run(cli) {
        Ok(0) => {}
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("error: {error:#}");
            std::process::exit(1);
        }
    }
}
