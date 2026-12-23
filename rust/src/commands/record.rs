//! `record`: records the screen, or stops the recording in progress.
use crate::{
    cli::{Args, Command, flag, opt},
    util::*,
};
use std::{fs, os::unix::process::CommandExt};

pub const COMMANDS: &[Command] = &[Command {
    name: "record",
    about: "Graba la pantalla; si ya se está grabando, termina la grabación",
    options: &[
        opt(&["--region"], "[zona]", "graba esta zona, «X,Y ANCHOxALTO»; si falta, se elige con el ratón"),
        flag(&["--fullscreen"], "graba el monitor activo entero"),
        flag(&["--sound"], "graba también el sonido"),
    ],
    needs: &["wf-recorder", "slurp", "pactl"],
    notify: true,
    run: record,
    ..Command::BASE
}];

fn record(a: Args) -> Res<i32> {
    if a.flag("--fullscreen") && a.flag("--region") {
        return Err("--region y --fullscreen no se pueden usar juntas".into());
    }
    let running = pids_of("wf-recorder");
    if !running.is_empty() {
        notify(&tr("Screen recording"), &tr("Recording saved"), &tr("It is in your videos folder"));
        running.into_iter().for_each(|p| signal(p, libc::SIGTERM));
        return Ok(0);
    }
    let dir = match setting_str("screenRecord.savePath") {
        s if s.is_empty() => videos(),
        s => expand(&s),
    };
    fs::create_dir_all(&dir).map_err(|e| fail(&dir, e))?;

    let mut target = Vec::new();
    if a.flag("--fullscreen") {
        let monitors = monitors();
        let name = monitors.iter().find(|m| m["focused"] == true).and_then(|m| m["name"].as_str());
        target.extend(["-o".to_owned(), name.ok_or("no hay ningún monitor activo")?.to_owned()]);
    } else {
        let region = a.value("--region").filter(|r| !r.is_empty()).map(str::to_owned);
        let Some(r) = region.or_else(|| chosen("slurp", &[])) else {
            notify(&tr("Screen recording"), &tr("Recording cancelled"), "");
            return Ok(1);
        };
        target.extend(["--geometry".to_owned(), r]);
    }
    if a.flag("--sound") {
        let sink = output("pactl", &["get-default-sink"]).filter(|s| !s.is_empty()).ok_or("no hay salida de audio")?;
        target.push(format!("--audio={sink}.monitor"));
    }
    let file = format!("recording_{}.mp4", now("%Y-%m-%d_%H.%M.%S"));
    notify(&tr("Screen recording"), &tr("Recording the screen"), &tr("Press the same keys again to stop"));
    // --no-damage: otherwise it waits for the screen to change, even to stop.
    let error = std::process::Command::new("wf-recorder")
        .args(["--pixel-format", "yuv420p", "--no-damage", "-f", &format!("./{file}"), "-t"])
        .args(target)
        .current_dir(dir)
        .exec();
    Err(format!("wf-recorder: {error}"))
}
