//! `sudo -n liminal-setup …` for the installer window: invented answers, so that its pages can be walked without any disk.
use crate::*;
use serde_json::Value;

pub fn pretend(args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "-n").collect();
    if args.first() != Some(&"liminal-setup") {
        return ExitCode::from(1);
    }
    let known = own("datos/instalador.json");
    let Ok(all) = read(&known).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())) else {
        return ExitCode::from(1);
    };
    match args.get(1) {
        Some(&"run") => all["run"].as_array().into_iter().flatten().for_each(|event| println!("{event}")),
        Some(what) => println!("{}", all[*what]),
        None => return ExitCode::from(1),
    }
    ExitCode::SUCCESS
}
