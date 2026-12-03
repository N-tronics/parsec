use std::{env, process::exit};

mod manifest;

fn run_swarm_peer() {}

fn run_joining_peer(manifest_path: &str) {}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("Mode not provided");
        exit(1);
    }

    match args[1].as_str() {
        "swarm" => run_swarm_peer(),
        "join" => {
            if args.len() < 3 {
                eprintln!("Manifest file path not provided");
                exit(1);
            }
            run_joining_peer(&args[2]);
        }
        mode => {
            eprintln!("Unknown mode {}!", mode);
            exit(1);
        }
    }
}
