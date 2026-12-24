fn main() -> std::process::ExitCode {
    lb_shell::run(std::env::args().skip(1).collect())
}
