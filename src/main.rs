fn main() -> std::process::ExitCode {
    let args = std::env::args().skip(1).collect();
    clot::cli::command(args).into()
}
