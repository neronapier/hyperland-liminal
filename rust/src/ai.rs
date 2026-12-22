//! Small AI helpers: Gemini for translations and wallpaper categories, Ollama for local models.
use crate::{i18n, image_ops, keyring, util::*};
use base64::{Engine, prelude::*};
use serde_json::{Value, json};
use std::{env, io::Cursor, path::Path};

const OLLAMA: &str = "http://localhost:11434";

pub fn run(mut args: Vec<String>) -> Res<i32> {
    let cmd = if args.is_empty() { String::new() } else { args.remove(0) };
    match cmd.as_str() {
        "translate" => translate(args),
        "categorize-wallpaper" => {
            let Some(image) = args.first().filter(|a| !a.is_empty()) else {
                println!("Usage: liminal ai categorize-wallpaper <image_path> [model] [prompt]");
                println!("Tip: set GEMINI_WALLPAPER_MODEL and/or GEMINI_WALLPAPER_PROMPT to provide defaults.");
                return Ok(1);
            };
            println!("{}", categorize(Path::new(image), args.get(1), args.get(2))?);
            Ok(0)
        }
        "ollama-models" => {
            // Without Ollama there are no models, which is not an error.
            let tags = get_json(&format!("{OLLAMA}/api/tags"), "").unwrap_or_default();
            println!("{}", Value::from(names(&tags)));
            Ok(0)
        }
        "loaded-models" => loaded_models(args),
        "primary-buffer" => primary_buffer(args),
        _ => Err("uso: liminal ai translate|categorize-wallpaper|ollama-models|loaded-models|primary-buffer".into()),
    }
}

fn names(list: &Value) -> Vec<String> {
    list["models"].as_array().into_iter().flatten().filter_map(|m| Some(m["name"].as_str()?.to_owned())).collect()
}

fn pick(arg: Option<&String>, var: &str, default: &str) -> String {
    let set = |s: &String| !s.is_empty();
    arg.cloned().filter(set).or_else(|| env::var(var).ok().filter(set)).unwrap_or_else(|| default.to_owned())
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

fn categorize(image: &Path, model: Option<&String>, prompt: Option<&String>) -> Res<String> {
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
    gemini(&pick(model, "GEMINI_WALLPAPER_MODEL", "gemini-2.5-flash"), &body)
}

fn translate(args: Vec<String>) -> Res<i32> {
    let Some(locale) = args.first().filter(|a| !a.is_empty()) else {
        println!("Usage: liminal ai translate <target_locale> [model]");
        return Ok(1);
    };
    if locale.contains('/') {
        return Err(format!("idioma no válido: {locale}"));
    }
    let result = translate_to(locale, &pick(args.get(1), "GEMINI_MODEL", "gemini-2.5-flash"));
    match &result {
        Ok(file) => say("Translation complete", &format!("Enjoy! In case you wanna refine it, the file is in {file}")),
        Err(e) => say("Translation failed", e),
    }
    result.map(|_| 0)
}

fn say(title: &str, body: &str) {
    quiet("notify-send", &[title, body, "-a", "Shell"]);
}

fn translate_to(locale: &str, model: &str) -> Res<String> {
    i18n::run(["update", "-l", "en_US", "--yes"].map(String::from).to_vec())?;
    let source = shell_dir().join("translations/en_US.json");
    let content = std::fs::read_to_string(&source).map_err(|e| format!("{}: {e}", source.display()))?;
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
    if !serde_json::from_str::<Value>(&text).is_ok_and(|v| v.is_object()) {
        return Err("Gemini devolvió una traducción que no es JSON válido".into());
    }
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

fn loaded_models(args: Vec<String>) -> Res<i32> {
    let mut a = Args(args);
    if a.flag(&["-h", "--help"]) {
        print!(
            "
 Lists the models Ollama has loaded.

 Usage: liminal ai loaded-models [options]

 Options:
  -j, --json_output        Prints result as a json object. Other output disabled. (Default: false)
  -p, --port [port number] Specify Ollama Server port (Default: 11434)
  -u, --ollama_url [url]   Specify Ollama Server URL (Default: http://localhost)
"
        );
        return Ok(0);
    }
    let json_out = a.flag(&["-j", "--json_output"]);
    let port = a.value(&["-p", "--port"])?.unwrap_or("11434".into());
    let url = a.value(&["-u", "--ollama_url"])?.unwrap_or("http://localhost".into());
    if let Some(x) = a.0.first() {
        println!("Unknown option: {x}");
        return Ok(1);
    }
    let base = format!("{url}:{port}");
    if json_out {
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

fn primary_buffer(args: Vec<String>) -> Res<i32> {
    let mut a = Args(args);
    let model = a.value(&["--model"])?;
    if let Some(x) = a.0.first() {
        println!("Unknown parameter: {x}");
        return Ok(1);
    }
    let model = model
        .or_else(|| Some(loaded(OLLAMA).ok()?.first()?["model"].as_str()?.to_owned()))
        .unwrap_or("llama3.2".into());
    let text = output("wl-paste", &["-p"]).unwrap_or_default().replace('\n', " ");
    let text = &text[..text.floor_char_boundary(2000)];
    let body = json!({ "model": model, "prompt": format!("{SELECTION_PROMPT} {text}"), "stream": false });
    let answer = post_json(&format!("{OLLAMA}/api/generate"), &[], &body, 600)
        .map(|r| r["response"].as_str().unwrap_or("").to_owned())
        .unwrap_or_else(|e| e);
    let title = if text.chars().count() <= 30 { text } else { "AI Response" };
    // «--»: the selection may start with a dash.
    quiet("notify-send", &["--app-name=Text selection query", "--expire-time=10000", "--", title, &answer]);
    Ok(0)
}
