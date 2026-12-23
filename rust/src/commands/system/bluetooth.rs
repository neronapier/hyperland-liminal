//! Pairing with a Bluetooth device. The interface does the rest by itself, but a keyboard or a
//! telephone asks for a code, and for that somebody has to answer BlueZ: this is its agent.
use crate::{cli::Command, util::*};
use dbus::{Message, Path, channel::MatchingReceiver, channel::Sender, message::MatchRule};
use serde_json::json;
use std::{
    cell::RefCell,
    io::{BufRead, Write},
    rc::Rc,
    sync::mpsc,
    time::Duration,
};

pub const COMMANDS: &[Command] = &[Command {
    name: "system bluetooth pair",
    args: "<dispositivo>",
    about: "Empareja un dispositivo (su ruta en BlueZ). Pregunta con líneas JSON y lee las respuestas de la entrada estándar",
    run: |a| pair(&a.rest[0]),
    ..Command::BASE
}];

const BLUEZ: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";
const MANAGER: &str = "org.bluez.AgentManager1";
const AGENT: &str = "/os/liminal/agent";

fn say(v: serde_json::Value) {
    println!("{v}");
    let _ = std::io::stdout().flush();
}

/// A question of BlueZ that waits for the user.
enum Waiting {
    Confirm(Message),
    Pin(Message),
    Number(Message),
}

fn refuse(m: &Message) -> Message {
    m.error(&"org.bluez.Error.Rejected".into(), c"rechazado")
}

fn reply(w: &Waiting, text: &str) -> Message {
    let text = text.trim();
    match w {
        Waiting::Confirm(m) if text == "yes" => m.method_return(),
        Waiting::Pin(m) if (1..=16).contains(&text.len()) => m.method_return().append1(text),
        Waiting::Number(m) => match text.parse::<u32>() {
            Ok(n) if n < 1_000_000 => m.method_return().append1(n),
            _ => refuse(m),
        },
        Waiting::Confirm(m) | Waiting::Pin(m) => refuse(m),
    }
}

fn pair(device: &str) -> Res<i32> {
    let path = Path::new(device).map_err(|_| "dispositivo no válido")?.into_static();
    let bus = Bus::system()?;
    let waiting: Rc<RefCell<Option<Waiting>>> = Rc::default();
    let kept = waiting.clone();
    let mut rule = MatchRule::new_method_call();
    rule.path = Some(AGENT.into());
    bus.raw().start_receive(
        rule,
        Box::new(move |m, c| {
            let code = |n: u32| format!("{n:06}");
            let answer = match m.member().as_deref().unwrap_or_default() {
                "RequestConfirmation" => {
                    say(json!({"ask": "confirm", "code": m.read2::<Path, u32>().map(|r| code(r.1)).unwrap_or_default()}));
                    kept.replace(Some(Waiting::Confirm(m)));
                    return true;
                }
                "RequestPinCode" => {
                    say(json!({"ask": "code"}));
                    kept.replace(Some(Waiting::Pin(m)));
                    return true;
                }
                "RequestPasskey" => {
                    say(json!({"ask": "code"}));
                    kept.replace(Some(Waiting::Number(m)));
                    return true;
                }
                "DisplayPinCode" => {
                    say(json!({"show": m.read2::<Path, &str>().map(|r| r.1.to_owned()).unwrap_or_default()}));
                    m.method_return()
                }
                "DisplayPasskey" => {
                    let typed = m.read3::<Path, u32, u16>().map(|r| (code(r.1), r.2)).unwrap_or_default();
                    say(json!({"show": typed.0, "typed": typed.1}));
                    m.method_return()
                }
                // The user has just asked to pair with it.
                "RequestAuthorization" | "AuthorizeService" | "Release" => m.method_return(),
                "Cancel" => {
                    kept.replace(None);
                    m.method_return()
                }
                _ => refuse(&m),
            };
            let _ = c.send(answer);
            true
        }),
    );
    let manager = bus.object(BLUEZ, "/org/bluez");
    manager.call::<_, ()>(MANAGER, "RegisterAgent", (Path::from(AGENT), "KeyboardDisplay"))?;
    manager.call::<_, ()>(MANAGER, "RequestDefaultAgent", (Path::from(AGENT),))?;

    // Pairing does not answer until the end, and meanwhile the questions arrive.
    let (tell, done) = mpsc::channel();
    std::thread::spawn(move || {
        let work = || -> Res {
            let bus = Bus::system()?;
            let d = bus.object(BLUEZ, path);
            if d.get::<bool>(DEVICE, "Paired") != Some(true) {
                d.call::<_, ()>(DEVICE, "Pair", ())?;
            }
            d.set(DEVICE, "Trusted", true)?;
            // Some, such as a telephone, have nothing to connect to: they are paired all the same.
            let _ = d.call::<_, ()>(DEVICE, "Connect", ());
            Ok(())
        };
        let _ = tell.send(work());
    });
    let (send, typed) = mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(l).is_err() {
                break;
            }
        }
    });
    loop {
        bus.raw().process(Duration::from_millis(100)).map_err(|e| format!("Bluetooth: {e}"))?;
        if let Ok(text) = typed.try_recv()
            && let Some(w) = waiting.take()
        {
            let _ = bus.raw().send(reply(&w, &text));
        }
        match done.try_recv() {
            Ok(Ok(())) => {
                say(json!({"done": true}));
                return Ok(0);
            }
            Ok(Err(e)) => {
                return Err(match e.to_lowercase() {
                    e if e.contains("canceled") || e.contains("rejected") => "se ha cancelado el emparejamiento".into(),
                    e if e.contains("authentication") => "el código no coincide, o el dispositivo no ha aceptado".into(),
                    e if e.contains("page-timeout") || e.contains("host is down") || e.contains("not available") => {
                        "el dispositivo no responde: acércalo y ponlo en modo de emparejamiento".into()
                    }
                    _ => format!("no se ha podido emparejar: {e}"),
                });
            }
            Err(mpsc::TryRecvError::Disconnected) => return Err("no se ha podido emparejar".into()),
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
}
