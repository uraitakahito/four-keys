//! four-keys の CLI（`four-keys`）。使い方は `four-keys --help`。
use std::process::ExitCode;

use clap::Parser;
use four_keys_cli::{Cli, local_offset, run};

fn main() -> ExitCode {
    // 手元の時差は、糸が 1 本の内（runtime を作る前）に読む（time の local-offset は、糸がいくつもあると読めない）。
    let offset = local_offset();
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("four-keys: runtime を作れない: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(cli, time::OffsetDateTime::now_utc(), offset)) {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("four-keys: {e}");
            ExitCode::FAILURE
        }
    }
}
