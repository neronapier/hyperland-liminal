//! The kernel with long support, next to the usual one: which there are, and which packages adding or removing it takes.
//! `liminal apps` does the rest, and puts it in the boot menu.
use crate::{cards, cli::Command, commands::apps, util::*};
use serde_json::json;
use std::path::Path;

pub const COMMANDS: &[Command] = &[Command {
    name: "system kernel",
    about: "El núcleo en uso y el de soporte prolongado (LTS), en JSON",
    run: |_| status(),
    ..Command::BASE
}];

const LTS: &str = "linux-lts";

fn status() -> Res<i32> {
    let installed = cards::installed(Path::new("/"));
    let extra = apps::other_kernels().into_iter().find(|(package, _)| package == LTS);
    let running = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_owned();
    let ours = Path::new("/usr/share/liminal-os").is_dir() && !Path::new("/run/archiso").exists();
    answer(&json!({
        // Only there is it known how to put it in the boot menu.
        "supported": ours && installed.iter().any(|p| p == "linux"),
        "lts": extra.is_some(),
        "version": extra.as_ref().map(|e| e.1.as_str()),
        "using": extra.is_some_and(|e| e.1 == running),
        "running": running,
        "add": added(&installed),
        "remove": removed(&installed),
    }))
}

/// With what makes the graphics card and other drivers work also with it.
fn added(installed: &[String]) -> Vec<&'static str> {
    let has = |n: &str| installed.iter().any(|p| p == n);
    let mut all = vec![LTS];
    if has("nvidia-open") {
        all.push("nvidia-open-lts");
    }
    // They are built for each kernel, and for that its headers are needed.
    if installed.iter().any(|p| p == "dkms" || p.ends_with("-dkms")) {
        all.push("linux-lts-headers");
    }
    all
}

fn removed(installed: &[String]) -> Vec<&'static str> {
    let all = ["nvidia-open-lts", "nvidia-lts", "linux-lts-headers", LTS];
    all.into_iter().filter(|n| installed.iter().any(|p| p == n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_with_it() {
        let system = |names: &str| names.split(' ').map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(added(&system("linux mesa")), ["linux-lts"]);
        assert_eq!(added(&system("linux nvidia-open nvidia-utils")), ["linux-lts", "nvidia-open-lts"]);
        assert_eq!(added(&system("linux dkms nvidia-580xx-dkms")), ["linux-lts", "linux-lts-headers"]);
        assert_eq!(removed(&system("linux linux-lts nvidia-open-lts vlc")), ["nvidia-open-lts", "linux-lts"]);
        assert!(removed(&system("linux")).is_empty());
    }
}
