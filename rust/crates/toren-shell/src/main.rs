fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(toren_shell::run_cli(&args));
}
