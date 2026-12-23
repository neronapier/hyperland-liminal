//! Small AI helpers: Gemini for translations and wallpaper categories, Ollama for local models.
use super::{i18n, keyring};
use crate::{
    cli::{Args, Command, flag, opt},
    graphics::image_ops,
    util::*,
};
use base64::{Engine, prelude::*};
use serde_json::{Map, Value, json};
use std::{env, io::Cursor, path::Path};

const OLLAMA: &str = "http://localhost:11434";

const MODEL: &str = "gemini-2.5-flash";

pub const COMMANDS: &[Command] = &[
    Command {
        name: "ai translate",
        args: "<idioma> [modelo]",
        about: "Traduce la interfaz con Gemini (GEMINI_MODEL cambia el modelo) y la pone en ese idioma",
        run: translate,
        ..Command::BASE
    },
    Command {
        name: "ai categorize-wallpaper",
        args: "<imagen> [modelo] [petición]",
        about: "Clasifica un fondo con Gemini; también se usan GEMINI_WALLPAPER_MODEL y GEMINI_WALLPAPER_PROMPT",
        run: |a| {
            println!("{}", categorize(Path::new(&a.rest[0]), a.arg(1), a.arg(2))?);
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "ai ollama-models",
        about: "Modelos instalados en Ollama, en JSON",
        run: |_| {
            // Without Ollama there are no models, which is not an error.
            let tags = get_json(&format!("{OLLAMA}/api/tags"), "").unwrap_or_default();
            println!("{}", Value::from(names(&tags)));
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "ai loaded-models",
        about: "Modelos que Ollama tiene en memoria y el archivo de cada uno",
        options: &[
            flag(&["-j", "--json_output"], "solo imprime JSON; sin conexión, una lista vacía"),
            opt(&["-p", "--port"], "<puerto>", "puerto de Ollama (11434)"),
            opt(&["-u", "--ollama_url"], "<url>", "servidor de Ollama (http://localhost)"),
        ],
        run: loaded_models,
        ..Command::BASE
    },
    Command {
        name: "ai primary-buffer",
        about: "Explica con Ollama el texto seleccionado con el ratón, en una notificación",
        options: &[opt(&["--model"], "<modelo>", "modelo que responde; por defecto, el que esté en memoria")],
        needs: &["wl-paste"],
        notify: true,
        run: primary_buffer,
        ..Command::BASE
    },
];

fn names(list: &Value) -> Vec<String> {
    list["models"].as_array().into_iter().flatten().filter_map(|m| Some(m["name"].as_str()?.to_owned())).collect()
}

fn pick(arg: Option<&str>, var: &str, default: &str) -> String {
    arg.map(str::to_owned).or_else(|| env::var(var).ok()).filter(|s| !s.is_empty()).unwrap_or_else(|| default.to_owned())
}

/// LIMINAL_GEMINI_URL replaces the server in tests.
fn gemini(model: &str, body: &Value) -> Res<String> {
    let secrets: Value = keyring::lookup().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let key = secrets["apiKeys"]["gemini"].as_str().filter(|k| !k.is_empty()).ok_or("falta la clave de Gemini")?;
    let base = pick(None, "LIMINAL_GEMINI_URL", "https://generativelanguage.googleapis.com");
    let url = format!("{base}/v1beta/models/{model}:generateContent");
    let res = post_json(&url, &[("x-goog-api-key", key)], body, 600)?;
    let text = res["candidates"][0]["content"]["parts"][0]["text"].as_str();
    text.map(str::to_owned).ok_or_else(|| "Gemini no devolvió texto".into())
}

pub fn categorize(image: &Path, model: Option<&str>, prompt: Option<&str>) -> Res<String> {
    let name = image.file_name().unwrap_or_default().to_string_lossy();
    let prompt = pick(prompt, "GEMINI_WALLPAPER_PROMPT", &format!("Categorize the wallpaper. Its file name is {name}"));
    let img = image_ops::open(image)?.to_rgb8();
    // Small and compressed, so it uploads fast.
    let h = (200.0 * img.height() as f64 / img.width() as f64).round().max(1.0) as u32;
    let img = image::imageops::resize(&img, 200, h, image::imageops::FilterType::Triangle);
    let mut jpg = Cursor::new(Vec::new());
    img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 50)).map_err(|e| e.to_string())?;
    let body = json!({
        "contents": [{ "parts": [
            { "inline_data": { "mime_type": "image/jpeg", "data": BASE64_STANDARD.encode(jpg.into_inner()) } },
            { "text": prompt }
        ]}],
        "generationConfig": {
            "responseMimeType": "text/x.enum",
            "responseSchema": {
                "type": "string",
                "enum": ["abstract", "anime", "city", "minimalist", "landscape", "plants", "person", "space"]
            },
            "temperature": 0
        }
    });
    gemini(&pick(model, "GEMINI_WALLPAPER_MODEL", MODEL), &body)
}

fn translate(a: Args) -> Res<i32> {
    let locale = &a.rest[0];
    if !locale.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(format!("idioma no válido: {locale}"));
    }
    let result = translate_to(locale, &pick(a.arg(1), "GEMINI_MODEL", MODEL));
    match &result {
        Ok(file) => say("Translation complete", &format!("Enjoy! In case you wanna refine it, the file is in {file}")),
        Err(e) => say("Translation failed", e),
    }
    result.map(|_| 0)
}

fn say(title: &str, body: &str) {
    quiet("notify-send", &["-a", "Shell", "--", title, body]);
}

/// Only the texts that were asked for, and with the same gaps to fill (`%1`). The rest stay in the original language.
fn usable(answer: Map<String, Value>, asked: &str) -> Map<String, Value> {
    let asked: Map<String, Value> = serde_json::from_str(asked).unwrap_or_default();
    let gaps = |s: &str| (1..=9).map(|n| s.contains(&format!("%{n}"))).collect::<Vec<_>>();
    answer.into_iter().filter(|(k, v)| asked.contains_key(k) && v.as_str().is_some_and(|v| gaps(v) == gaps(k))).collect()
}

fn translate_to(locale: &str, model: &str) -> Res<String> {
    // Only read: a change in an installed file would make updates leave it alone.
    let content = i18n::current_texts(&shell_dir())?;
    let prompt = format!(
        "You are to translate the user interface of a **desktop shell**. Given a JSON object of key-value pairs, \
         return a JSON with the same structure, with keys unchanged and values translated to {locale}. \
         Be as **concise** as possible to save screen space, and make sure terminology is relevant \
         (e.g. \"discharging\" refers to the battery status).\n```\n{}\n```\n",
        content.trim_end()
    );
    say(
        "Translation started",
        "Will take 2 minutes, and you'll be notified when it's done, so feel free to do something else in the meantime.",
    );
    let body = json!({
        "contents": [{ "parts": [{ "text": prompt }] }],
        "generationConfig": { "temperature": 0, "responseMimeType": "application/json" }
    });
    let text = gemini(model, &body)?;
    // Never leave a broken file as the interface language.
    let Ok(Value::Object(answer)) = serde_json::from_str(&text) else {
        return Err("Gemini devolvió una traducción que no es JSON válido".into());
    };
    let text = serde_json::to_string_pretty(&usable(answer, &content)).map_err(|e| e.to_string())?;
    let file = config().join(format!("illogical-impulse/translations/{locale}.json"));
    write(&file, text + "\n")?;
    set_setting("language.ui", locale.into())?;
    Ok(file.display().to_string())
}

/// Models Ollama has in memory, with the file each one was loaded from.
fn loaded(base: &str) -> Res<Vec<Value>> {
    let list = names(&get_json(&format!("{base}/api/ps"), "")?);
    Ok(list
        .into_iter()
        .map(|name| {
            let info = post_json(&format!("{base}/api/show"), &[], &json!({ "name": name }), 30).unwrap_or_default();
            let path = info["modelfile"].as_str().unwrap_or("").lines().find_map(|l| l.strip_prefix("FROM "));
            json!({ "model": name, "path": path.unwrap_or("").trim() })
        })
        .collect())
}

fn loaded_models(a: Args) -> Res<i32> {
    let base = format!("{}:{}", a.value("--ollama_url").unwrap_or("http://localhost"), a.number("--port", 11434u16)?);
    if a.flag("--json_output") {
        println!("{}", Value::from(loaded(&base).unwrap_or_default()));
        return Ok(0);
    }
    println!("\nConnecting to {base}\n");
    let Ok(models) = loaded(&base) else {
        println!("Could not connect to Ollama. Check the ollama_url parameter and that the server is running\n");
        return Ok(1);
    };
    if models.is_empty() {
        println!("\n\n Warning: No running Ollama models detected!\n");
        return Ok(0);
    }
    println!("\nModel Found: ");
    for m in models {
        println!("\n  \"model\": {},\n  \"path\": {}", m["model"], m["path"]);
    }
    println!();
    Ok(0)
}

const SELECTION_PROMPT: &str = "You are a helpful, quick assistant that provides brief and concise explanation \
to given content in at most 100 characters. If the given content is not in English, translate \
it to English. If the content is an English word, provide its meaning. If the content is a name, \
provide some info about it. For a math expression, provide a simplification, \
each step on a line following this style: `2x=11 (subtract 7 from both sides)`. \
If you do not know the answer, simply say 'No info available'. \
Only respond for the appropriate case and use as little text as possible.\
The content:";

fn primary_buffer(a: Args) -> Res<i32> {
    let text = output("wl-paste", &["-p"]).unwrap_or_default().replace('\n', " ");
    if text.is_empty() {
        return Err("no hay texto seleccionado".into());
    }
    let model = a
        .value("--model")
        .map(str::to_owned)
        .or_else(|| Some(loaded(OLLAMA).ok()?.first()?["model"].as_str()?.to_owned()))
        .unwrap_or("llama3.2".into());
    let text = &text[..text.floor_char_boundary(2000)];
    let body = json!({ "model": model, "prompt": format!("{SELECTION_PROMPT} {text}"), "stream": false });
    let reply = post_json(&format!("{OLLAMA}/api/generate"), &[], &body, 600).map_err(|e| {
        if e.contains("Connection refused") { "Ollama no está en marcha: inícialo o instálalo".into() } else { e }
    })?;
    let answer = reply["response"].as_str().filter(|r| !r.trim().is_empty()).ok_or("Ollama no devolvió texto")?;
    let title = if text.chars().count() <= 30 { text } else { "AI Response" };
    // «--»: the selection may start with a dash.
    quiet("notify-send", &["--app-name=Text selection query", "--expire-time=10000", "--", title, answer]);
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_translations_are_left_out() {
        let answer = json!({"Hi": "Hola", "%1 left": "quedan %1", "%1 of %2": "%1", "Bye": {"a": 1}, "Other": "x"});
        let asked = r#"{"Hi": "Hi", "%1 left": "", "%1 of %2": "", "Bye": ""}"#;
        let kept = usable(answer.as_object().unwrap().clone(), asked);
        assert_eq!(Value::Object(kept), json!({"Hi": "Hola", "%1 left": "quedan %1"}));
    }
}
