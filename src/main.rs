fn main() {
    std::process::exit(atm::run(std::env::args().skip(1).collect()))
}
