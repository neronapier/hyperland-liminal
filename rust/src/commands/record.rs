//! `record`: records the screen, or stops the recording in progress.
use crate::{
    cli::{Args, Command, flag, opt},
    util::*,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const COMMANDS: &[Command] = &[Command {
    name: "record",
    about: "Graba la pantalla; si ya se está grabando, termina la grabación",
    options: &[
        opt(&["--region"], "[zona]", "graba esta zona, «X,Y ANCHOxALTO»; si falta, se elige con el ratón"),
        flag(&["--fullscreen"], "graba el monitor activo entero"),
        flag(&["--sound"], "graba también lo que suena"),
        flag(&["--mic"], "graba también el micrófono, aunque en los ajustes esté apagado"),
        flag(&["--stop"], "solo termina la grabación; si no hay ninguna, no hace nada"),
    ],
    needs: &["wf-recorder", "slurp", "pactl", "pw-dump", "pw-link"],
    notify: true,
    run: record,
    ..Command::BASE
}];

const RECORDER: &str = "wf-recorder";

/// While something is being recorded: what, since when and by which process. `privacy watch` reads it.
pub fn state_file() -> PathBuf {
    runtime_file("recording")
}

/// Our recording in progress: its process and what the file says. The file may have been left behind.
pub fn current() -> Option<(i32, Value)> {
    let state = read_json(&state_file())?;
    let pid = i32::try_from(state["pid"].as_i64()?).ok()?;
    let read = |what: &str| fs::read_to_string(format!("/proc/{pid}/{what}")).unwrap_or_default();
    // Without arguments it has ended, and only waits for its parent to notice.
    (read("comm").trim_end() == RECORDER && !read("cmdline").is_empty()).then_some((pid, state))
}

fn record(a: Args) -> Res<i32> {
    if a.flag("--fullscreen") && a.flag("--region") {
        return Err("--region y --fullscreen no se pueden usar juntas".into());
    }
    // Whoever started it waits for the file to be complete, and says so.
    if a.flag("--stop") {
        current().into_iter().for_each(|(p, _)| signal(p, libc::SIGTERM));
        return Ok(0);
    }
    let running = pids_of(RECORDER);
    if !running.is_empty() {
        running.into_iter().for_each(|p| signal(p, libc::SIGTERM));
        return Ok(0);
    }
    let dir = match setting_str("screenRecord.savePath") {
        s if s.is_empty() => videos(),
        s => expand(&s),
    };
    fs::create_dir_all(&dir).map_err(|e| fail(&dir, e))?;

    let sound = a.flag("--sound");
    let wanted = a.flag("--mic") || setting("screenRecord.microphone").and_then(|v| v.as_bool()).unwrap_or(false);
    // Before choosing the region: it is annoying to find out afterwards.
    let mic = if wanted { Some(microphone().ok_or("no hay ningún micrófono")?) } else { None };

    let mut target = Vec::new();
    if a.flag("--fullscreen") {
        target.extend(["-o".to_owned(), focused_monitor()?]);
    } else {
        let region = a.value("--region").filter(|r| !r.is_empty()).map(str::to_owned);
        let Some(r) = region.or_else(|| chosen("slurp", &[])) else {
            notify(&tr("Screen recording"), &tr("Recording cancelled"), "");
            return Ok(1);
        };
        target.extend(["--geometry".to_owned(), r]);
    }
    if sound {
        let sink = output("pactl", &["get-default-sink"]).filter(|s| !s.is_empty()).ok_or("no hay salida de audio")?;
        target.push(format!("--audio={sink}.monitor"));
    } else if let Some(m) = &mic {
        target.push(format!("--audio={m}"));
    }
    let file = format!("recording_{}.mp4", now("%Y-%m-%d_%H.%M.%S"));
    // --no-damage: otherwise it waits for the screen to change, even to stop.
    let mut child = std::process::Command::new(RECORDER)
        .args(["--pixel-format", "yuv420p", "--no-damage", "-f", &format!("./{file}"), "-t"])
        .args(target)
        .current_dir(&dir)
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("{RECORDER}: {e}"))?;
    let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let state = json!({ "pid": child.id(), "since": since, "sound": sound, "mic": mic.is_some() });
    // Without it there is no notice in the bar, which is worse than no recording.
    if let Err(e) = write(&state_file(), state.to_string()) {
        signal(child.id() as i32, libc::SIGTERM);
        let _ = child.wait();
        return Err(e);
    }
    notify(&tr("Screen recording"), &tr("Recording the screen"), &tr("Press the same keys again to stop"));
    let mixed = match &mic {
        Some(m) if sound => add_microphone(child.id(), m),
        _ => true,
    };
    if !mixed {
        notify(&tr("Screen recording"), &tr("The microphone is not being recorded"), &tr("The rest is still being recorded"));
        let _ = write(&state_file(), json!({ "pid": child.id(), "since": since, "sound": sound, "mic": false }).to_string());
    }
    let done = child.wait();
    let _ = fs::remove_file(state_file());
    let saved = fs::metadata(dir.join(&file)).is_ok_and(|m| m.len() > 0);
    if done.is_ok_and(|s| s.success()) && saved {
        notify(&tr("Screen recording"), &tr("Recording saved"), &tr("It is in your videos folder"));
        return Ok(0);
    }
    Err("la grabación se ha interrumpido".into())
}

/// The one chosen in the settings. Without any, the system offers what comes out of the speakers.
fn microphone() -> Option<String> {
    output("pactl", &["get-default-source"]).filter(|s| !s.is_empty() && !s.starts_with('@') && !s.ends_with(".monitor"))
}

/// The recorder only listens to one thing. PipeWire adds up everything that is connected to the same input, so the
/// microphone is connected there too: nothing to undo later, and nothing new in the list of outputs of the user.
fn add_microphone(recorder: u32, mic: &str) -> bool {
    for _ in 0..30 {
        let dump = output("pw-dump", &[]).and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or_default();
        let links = links(&dump, recorder, mic);
        if !links.is_empty() {
            return links.iter().all(|(from, to)| quiet("pw-link", &[&from.to_string(), &to.to_string()]));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// What has to be connected, from the ports of the microphone to those of the recorder.
fn links(dump: &Value, recorder: u32, mic: &str) -> Vec<(u64, u64)> {
    let all = || dump.as_array().into_iter().flatten();
    // Numbers come with or without quotes, depending on who has written them.
    let number = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
    let node = |f: &dyn Fn(&Value) -> bool| {
        all().find(|o| o["type"] == "PipeWire:Interface:Node" && f(&o["info"]["props"])).and_then(|o| o["id"].as_u64())
    };
    let ports = |node: u64, direction: &str| -> Vec<(u64, String)> {
        all()
            .filter(|o| o["type"] == "PipeWire:Interface:Port" && o["info"]["direction"] == direction)
            .filter(|o| number(&o["info"]["props"]["node.id"]) == Some(node))
            .filter_map(|o| Some((o["id"].as_u64()?, o["info"]["props"]["audio.channel"].as_str().unwrap_or("").to_owned())))
            .collect()
    };
    let to = node(&|p| number(&p["application.process.id"]) == Some(recorder.into()) && p["media.class"] == "Stream/Input/Audio");
    let from = node(&|p| p["node.name"] == mic);
    let (Some(from), Some(to)) = (from, to) else { return vec![] };
    let (from, to) = (ports(from, "output"), ports(to, "input"));
    let pair = |(id, channel): &(u64, String)| {
        let same: Vec<_> = from.iter().filter(|f| f.1 == *channel).collect();
        // With only one microphone it goes to both sides.
        let same = if same.is_empty() { from.iter().collect() } else { same };
        same.into_iter().map(|f| (f.0, *id)).collect::<Vec<_>>()
    };
    to.iter().flat_map(pair).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(channels: &[&str]) -> Value {
        let node = |id: u32, props: Value| json!({ "id": id, "type": "PipeWire:Interface:Node", "info": { "props": props } });
        let port = |id: usize, node: u32, direction: &str, channel: &str| {
            json!({ "id": id, "type": "PipeWire:Interface:Port",
                "info": { "direction": direction, "props": { "node.id": node, "audio.channel": channel } } })
        };
        let mut all = vec![
            node(52, json!({ "node.name": "alsa_input.interno", "media.class": "Audio/Source" })),
            node(70, json!({ "application.process.id": "901", "media.class": "Stream/Input/Audio" })),
            node(71, json!({ "application.process.id": 902, "media.class": "Stream/Input/Audio" })),
            port(80, 71, "input", "FL"),
            port(81, 71, "input", "FR"),
            port(82, 70, "input", "FL"),
            port(83, 52, "input", "FL"),
        ];
        all.extend(channels.iter().enumerate().map(|(n, c)| port(90 + n, 52, "output", c)));
        Value::Array(all)
    }

    #[test]
    fn the_microphone_goes_to_the_recorder_and_to_nobody_else() {
        assert_eq!(links(&dump(&["FL", "FR"]), 902, "alsa_input.interno"), [(90, 80), (91, 81)]);
        assert_eq!(links(&dump(&["MONO"]), 902, "alsa_input.interno"), [(90, 80), (90, 81)]);
        assert_eq!(links(&dump(&["FL", "FR"]), 901, "alsa_input.interno"), [(90, 82)]);
    }

    #[test]
    fn it_waits_until_both_are_there() {
        assert!(links(&dump(&["FL"]), 903, "alsa_input.interno").is_empty());
        assert!(links(&dump(&["FL"]), 902, "otro").is_empty());
        assert!(links(&dump(&[]), 902, "alsa_input.interno").is_empty());
        assert!(links(&Value::Null, 902, "alsa_input.interno").is_empty());
    }
}
