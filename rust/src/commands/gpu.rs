//! `gpu clean`: frees video memory by closing (SIGTERM) known local AI programs. Used by the bar's button.
//! Any other Python program, such as a training run, is left alone.
use crate::{cli::Command, util::*};
use regex::Regex;
use std::{fs, path::Path, thread::sleep, time::Duration};

// nvidia-smi is not in `needs`: it comes with the driver, and only on computers with NVIDIA.
pub const COMMANDS: &[Command] = &[Command {
    name: "gpu clean",
    about: "Libera memoria de la GPU cerrando los programas de IA conocidos",
    run: |_| clean(),
    ..Command::BASE
}];

fn clean() -> Res<i32> {
    let Some(before) = used_mib() else {
        tell("dialog-error", "No se pudo limpiar la GPU", "nvidia-smi no responde");
        return Ok(1);
    };
    let pids = ai_pids();
    if pids.is_empty() {
        tell("dialog-information", "GPU sin IA cargada", "No había nada que limpiar");
        return Ok(0);
    }
    pids.iter().for_each(|&p| signal(p, libc::SIGTERM));
    let alive = || pids.iter().filter(|p| Path::new(&format!("/proc/{p}")).exists()).map(i32::to_string).collect::<Vec<_>>();
    for _ in 0..40 {
        if alive().is_empty() {
            break;
        }
        sleep(Duration::from_millis(250));
    }
    let left = alive();
    sleep(Duration::from_millis(500));

    let after = used_mib().unwrap_or(before);
    let detail = format!("{:.1} GB liberados, {:.1} GB en uso", (before - after).max(0.0) / 1024.0, after / 1024.0);
    if !left.is_empty() {
        tell("dialog-warning", "Limpieza incompleta", &format!("{detail}. Siguen activos: {}", left.join(" ")));
        return Ok(1);
    }
    tell("dialog-information", "GPU limpia", &detail);
    Ok(0)
}

fn used_mib() -> Option<f64> {
    let out = output("nvidia-smi", &["--query-gpu=memory.used", "-i", "0", "--format=csv,noheader,nounits"])?;
    out.lines().next()?.trim().parse::<u32>().ok().map(f64::from)
}

fn tell(icon: &str, title: &str, body: &str) {
    quiet("notify-send", &["-a", "Limpiar GPU", "-i", icon, title, body]);
    println!("{title}: {body}");
}

/// This user's AI processes among those using the GPU.
fn ai_pids() -> Vec<i32> {
    let out = output("nvidia-smi", &["--query-compute-apps=pid", "--format=csv,noheader"]).unwrap_or_default();
    let on_gpu: Vec<i32> = out.lines().filter_map(|l| l.trim().parse().ok()).collect();
    processes()
        .into_iter()
        .filter(|(pid, _, argv)| {
            on_gpu.contains(pid) && is_ai(argv, &fs::read_link(format!("/proc/{pid}/cwd")).unwrap_or_default())
        })
        .map(|p| p.0)
        .collect()
}

fn base(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

fn is_ai(argv: &[String], cwd: &Path) -> bool {
    let matches = |re: &str, s: &str| Regex::new(re).unwrap().is_match(s);
    let Some(exe) = argv.first().map(|a| base(a)) else { return false };
    if matches(r"^(llama-server|llama-cli|ollama|koboldcpp.*|whisper-(cli|server)|(vllm|sglang)(::.*)?)$", &exe.to_lowercase()) {
        return true;
    }
    if !matches(r"^python[0-9.]*$", exe) {
        return false;
    }
    // What Python runs: a module (-m x) or a script name, never its arguments.
    let mut args = argv[1..].iter();
    let what = loop {
        match args.next().map(String::as_str) {
            None | Some("-c") => return false,
            Some("-m") => break args.next().cloned().unwrap_or_default(),
            Some(a) if a.starts_with('-') => {}
            // ComfyUI runs as «python main.py»: the folder tells.
            Some("main.py") => break cwd.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            Some(a) => break base(a.strip_suffix("/main.py").unwrap_or(a)).to_owned(),
        }
    };
    matches(r"^((vllm|sglang|koboldcpp|whisper)(\.[a-z0-9_.]+)?|comfyui.*)$", &what.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ai(cmd: &str, cwd: &str) -> bool {
        is_ai(&cmd.split(' ').map(str::to_owned).collect::<Vec<_>>(), Path::new(cwd))
    }

    #[test]
    fn closes_known_servers() {
        for c in [
            "/usr/bin/llama-server -m modelo.gguf",
            "llama-cli",
            "/opt/ollama serve",
            "koboldcpp-linux-x64",
            "whisper-server --port 1",
            "VLLM::Worker_TP0",
            "python -m vllm.entrypoints.openai.api_server --model x",
            "/venv/bin/python3.12 -u -m sglang.launch_server",
            "python3 /venv/bin/vllm serve x",
            "python koboldcpp.py",
            "python3 /venv/bin/whisper audio.wav",
            "python /srv/ComfyUI/main.py --listen",
        ] {
            assert!(ai(c, "/tmp"), "{c}");
        }
        assert!(ai("python main.py", "/srv/ComfyUI"));
        assert!(ai("python -s main.py", "/srv/comfyui-dev"));
    }

    #[test]
    fn leaves_the_rest_alone() {
        for c in [
            "python train.py --model vllm",
            "python main.py",
            "python /srv/entrenamiento/main.py --out /srv/ComfyUI",
            "python -m torch.distributed.run vllm",
            "python -c import/vllm",
            "python",
            "python -m",
            "pythonista -m vllm",
            "blender llama-server",
            "/usr/bin/Hyprland",
            "",
        ] {
            assert!(!ai(c, "/srv/entrenamiento"), "{c}");
        }
        assert!(!ai("python train.py", "/srv/ComfyUI"));
        assert!(!is_ai(&[], Path::new("/")));
    }
}
