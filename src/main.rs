use std::env;
use std::process;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let handle = std::thread::Builder::new()
        .name("zheng-main".into())
        .stack_size(32 * 1024 * 1024)
        .spawn(move || braiter::driver::run_cli(&args))
        .expect("failed to spawn main compiler thread");
    match handle.join() {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            eprintln!("{err}");
            process::exit(1);
        }
        Err(_) => {
            eprintln!("internal compiler error: compiler thread panicked");
            process::exit(101);
        }
    }
}
