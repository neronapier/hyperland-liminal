//! D-Bus, the official way to ask the system for changes. Services ask for permission through
//! polkit by themselves, and what travels here (passwords included) never shows in a command line.
use super::*;
use dbus::{
    Message, Path,
    arg::{AppendAll, Arg, ArgType, Get, PropMap, ReadAll, RefArg, Variant},
    blocking::LocalConnection,
};
use std::time::Duration;

/// Reading is immediate, but a change may wait until the user types a password.
const ASK: Duration = Duration::from_secs(300);
/// Those of systemd do not wait for the password longer than this, and then answer that there was no reply.
const PATIENCE: Duration = Duration::from_secs(24);

pub struct Bus(LocalConnection);

/// One object of a service.
pub struct Object<'a> {
    bus: &'a Bus,
    service: &'a str,
    path: Path<'a>,
}

impl Bus {
    pub fn system() -> Res<Self> {
        LocalConnection::new_system().map(Self).map_err(|e| format!("no hay conexión con el sistema (D-Bus): {}", text(&e)))
    }

    pub fn session() -> Res<Self> {
        LocalConnection::new_session().map(Self).map_err(|e| format!("no hay conexión con la sesión (D-Bus): {}", text(&e)))
    }

    pub fn object<'a>(&'a self, service: &'a str, path: impl Into<Path<'a>>) -> Object<'a> {
        Object { bus: self, service, path: path.into() }
    }

    /// Who offers a service now; None if nobody does.
    pub fn owner(&self, service: &str) -> Option<String> {
        let me = self.object("org.freedesktop.DBus", "/org/freedesktop/DBus");
        me.call::<_, (String,)>("org.freedesktop.DBus", "GetNameOwner", (service,)).ok().map(|r| r.0)
    }

    pub fn raw(&self) -> &LocalConnection {
        &self.0
    }
}

impl Object<'_> {
    pub fn call<A: AppendAll, R: ReadAll>(&self, interface: &str, method: &str, args: A) -> Res<R> {
        let mut m = Message::new_method_call(self.service, self.path.clone(), interface, method)?;
        m.append_all(args);
        let m = interactive(m).ok_or_else(|| format!("llamada no válida: {method}"))?;
        let asked = std::time::Instant::now();
        let mut answer = self.bus.0.channel().send_with_reply_and_block(m, ASK).map_err(|e| {
            let late = (PATIENCE..ASK).contains(&asked.elapsed()) && e.name().is_some_and(|n| n.ends_with("NoReply"));
            if late { "ha pasado demasiado tiempo sin escribir la contraseña: vuelve a intentarlo".into() } else { text(&e) }
        })?;
        answer.as_result().map_err(|e| text(&e))?;
        R::read(&mut answer.iter_init()).map_err(|e| format!("respuesta inesperada de {method}: {e}"))
    }

    /// With its own limit and the error as the service gives it, whose name says more than its text. The service is not told
    /// that it can ask for permission; in exchange, `args` can carry open files.
    pub fn attempt<A: AppendAll, R: ReadAll>(
        &self,
        limit: Duration,
        interface: &str,
        method: &str,
        args: A,
    ) -> Result<R, dbus::Error> {
        let wrong = |e: String| dbus::Error::new_failed(&e);
        let mut m = Message::new_method_call(self.service, self.path.clone(), interface, method).map_err(wrong)?;
        m.append_all(args);
        let mut answer = self.bus.0.channel().send_with_reply_and_block(m, limit)?;
        answer.as_result()?;
        R::read(&mut answer.iter_init()).map_err(|e| wrong(format!("respuesta inesperada de {method}: {e}")))
    }

    /// A property, or None if it does not exist or is of another type.
    pub fn get<T: for<'b> Get<'b> + Arg>(&self, interface: &str, name: &str) -> Option<T> {
        self.call::<_, (Variant<T>,)>("org.freedesktop.DBus.Properties", "Get", (interface, name)).ok().map(|v| v.0.0)
    }

    pub fn set<T: Arg + dbus::arg::Append>(&self, interface: &str, name: &str, value: T) -> Res {
        self.call("org.freedesktop.DBus.Properties", "Set", (interface, name, Variant(value)))
    }
}

/// Lets the service ask the user for permission. The crate has no function for it, so the flag
/// (0x4, in the third byte of the header) is set in the message as it travels.
fn interactive(mut m: Message) -> Option<Message> {
    m.set_serial(1);
    let mut bytes = vec![];
    m.marshal(|part| {
        bytes.extend_from_slice(part);
        Ok::<_, ()>(())
    })
    .ok()?;
    *bytes.get_mut(2)? |= 0x4;
    // The copy has no serial: the connection gives it one.
    Message::demarshal(&bytes).ok()?.duplicate().ok()
}

/// The user said no, or does not have the right: the interface tells it apart by the exit code, as with pkexec.
pub const DENIED: &str = "no se ha dado permiso para hacer el cambio";
pub const DENIED_CODE: i32 = 126;

/// What the user can understand of an error.
fn text(e: &dbus::Error) -> String {
    let name = e.name().unwrap_or_default();
    let message = e.message().unwrap_or_default().trim();
    let denied = ["NotAuthorized", "PermissionDenied", "AccessDenied", "InteractiveAuthorizationRequired"];
    if denied.iter().any(|d| name.contains(d)) {
        return DENIED.into();
    }
    if name.ends_with("ServiceUnknown") || name.ends_with("NameHasNoOwner") {
        return "el servicio del sistema que hace esto no está en marcha".into();
    }
    if name.ends_with("NoReply") || name.ends_with("Timeout") {
        return "el sistema no responde".into();
    }
    if message.is_empty() { name.to_owned() } else { message.to_owned() }
}

/// What a service answers, as JSON: easier to go through, and to write down in a test.
pub fn json_of(v: &dyn RefArg) -> serde_json::Value {
    use serde_json::Value;
    let inside = || v.as_iter().into_iter().flatten();
    match v.arg_type() {
        ArgType::Variant => inside().next().map_or(Value::Null, json_of),
        ArgType::Array if v.signature().starts_with("a{") => {
            let mut all = serde_json::Map::new();
            let mut pairs = inside();
            while let (Some(k), Some(v)) = (pairs.next(), pairs.next()) {
                all.insert(ref_str(k), json_of(v));
            }
            Value::Object(all)
        }
        ArgType::Array | ArgType::Struct => inside().map(json_of).collect(),
        ArgType::Boolean => (v.as_i64() == Some(1)).into(),
        ArgType::Double => v.as_f64().into(),
        _ => v
            .as_str()
            .map(Value::from)
            .or_else(|| v.as_u64().map(Value::from))
            .or_else(|| v.as_i64().map(Value::from))
            .unwrap_or_default(),
    }
}

/// The value of a property as text; paths and numbers too.
pub fn prop_str(map: &PropMap, key: &str) -> String {
    map.get(key).map(|v| ref_str(&v.0)).unwrap_or_default()
}

pub fn ref_str(v: &dyn RefArg) -> String {
    match v.arg_type() {
        ArgType::Variant => v.as_iter().and_then(|mut i| i.next().map(ref_str)).unwrap_or_default(),
        _ => v.as_str().map(str::to_owned).or_else(|| v.as_i64().map(|n| n.to_string())).unwrap_or_default(),
    }
}
