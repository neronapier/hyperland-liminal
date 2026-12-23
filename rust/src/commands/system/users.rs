//! Accounts of the computer, through AccountsService. Passwords arrive by the standard input and
//! leave this program already encrypted.
use super::{CHANGE, admin, admin_with};
use crate::{
    cli::{Args, Command, flag},
    util::*,
};
use dbus::{
    Path,
    arg::{RefArg, Variant},
};
use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString},
    fs,
    io::Write as _,
    process::Stdio,
    time::Duration,
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system users",
        about: "Cuentas de las personas que usan el equipo, en JSON",
        run: |_| list(),
        ..Command::BASE
    },
    Command {
        name: "system users add",
        args: "<cuenta> <nombre>",
        about: "Crea una cuenta; la contraseña se lee de la entrada estándar",
        options: &[flag(&["--admin"], "puede administrar el equipo")],
        run: add,
        ..Command::BASE
    },
    Command {
        name: "system users remove",
        args: "<cuenta>",
        about: "Borra una cuenta",
        options: &[flag(&["--files"], "borra también su carpeta personal")],
        run: remove,
        ..Command::BASE
    },
    Command {
        name: "system users name",
        args: "<cuenta> <nombre>",
        about: "Cambia el nombre que se muestra",
        run: |a| {
            let name = checked_name(&a.rest[1])?;
            user(&Bus::system()?, &a.rest[0], |u| u.call(USER, "SetRealName", (name.as_str(),)))
        },
        ..Command::BASE
    },
    Command {
        name: "system users photo",
        args: "<cuenta> [archivo]",
        about: "Cambia la foto de una cuenta; sin archivo, la quita",
        run: photo,
        ..Command::BASE
    },
    Command {
        name: "system users admin",
        args: "<cuenta> <on|off>",
        about: "Da o quita el permiso para administrar el equipo",
        run: |a| {
            let on = on_off(&a.rest[1])?;
            let bus = Bus::system()?;
            if !on && people(&bus)?.iter().filter(|u| u["admin"] == true && u["name"] != a.rest[0].as_str()).count() == 0 {
                return Err("tiene que quedar al menos un administrador".into());
            }
            user(&bus, &a.rest[0], |u| u.call(USER, "SetAccountType", (i32::from(on),)))
        },
        ..Command::BASE
    },
    Command {
        name: "system users autologin",
        args: "<cuenta> <on|off>",
        about: "Entra con esta cuenta al encender, sin pedir la contraseña",
        run: |a| {
            admin(&["autologin", if on_off(&a.rest[1])? { &a.rest[0] } else { "-" }])?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system users password",
        args: "<cuenta>",
        about: "Cambia la contraseña. Por la entrada estándar: la nueva, y antes la actual si la cuenta es la propia",
        run: password,
        ..Command::BASE
    },
];

const SERVICE: &str = "org.freedesktop.Accounts";
const ROOT: &str = "/org/freedesktop/Accounts";
const USER: &str = "org.freedesktop.Accounts.User";

fn user(bus: &Bus, name: &str, f: impl FnOnce(&Object) -> Res) -> Res<i32> {
    let (path,): (Path<'static>,) = bus.object(SERVICE, ROOT).call(SERVICE, "FindUserByName", (name,))?;
    f(&bus.object(SERVICE, path))?;
    Ok(0)
}

fn me() -> String {
    // SAFETY: getuid has no conditions.
    let id = unsafe { libc::getuid() }.to_string();
    let all = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let mine = all.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.get(2) == Some(&id.as_str()));
    mine.map(|f| f[0].to_owned()).unwrap_or_default()
}

/// Who enters without a password: the last file that says it wins, as SDDM reads them.
fn autologin() -> String {
    let mut files: Vec<_> = fs::read_dir("/etc/sddm.conf.d").into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    files.push("/etc/sddm.conf".into());
    let mut found = String::new();
    for f in files {
        let text = fs::read_to_string(f).unwrap_or_default();
        let mut inside = false;
        for l in text.lines().map(str::trim) {
            match l.split_once('=') {
                _ if l.starts_with('[') => inside = l == "[Autologin]",
                Some((k, v)) if inside && k.trim() == "User" => found = v.trim().to_owned(),
                _ => {}
            }
        }
    }
    found
}

fn people(bus: &Bus) -> Res<Vec<Value>> {
    let accounts = bus.object(SERVICE, ROOT);
    let (me, enters) = (me(), autologin());
    // Asked one by one: the service only lists those that have entered some time, and making it
    // know the rest (CacheUser) asks for permission.
    let text = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let names = text.lines().filter_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() == 7 && f[2].parse().is_ok_and(|id: u32| (1000..60_000).contains(&id))).then_some(f[0])
    });
    let paths = names.filter_map(|n| accounts.call::<_, (Path<'static>,)>(SERVICE, "FindUserByName", (n,)).ok()).map(|p| p.0);
    let mut all: Vec<Value> = paths
        .filter_map(|p| {
            let u = bus.object(SERVICE, p);
            let name = u.get::<String>(USER, "UserName")?;
            let photo = u.get::<String>(USER, "IconFile").unwrap_or_default();
            Some(json!({
                "name": name,
                "realName": u.get::<String>(USER, "RealName").filter(|n| !n.is_empty()).unwrap_or_else(|| name.clone()),
                "photo": Some(photo).filter(|f| std::path::Path::new(f).is_file()),
                "admin": u.get::<i32>(USER, "AccountType") == Some(1),
                "me": name == me,
                "autologin": name == enters,
                "home": u.get::<String>(USER, "HomeDirectory"),
            }))
        })
        .collect();
    all.sort_by_key(|u| (u["me"] != true, u["realName"].as_str().map(str::to_lowercase)));
    Ok(all)
}

fn list() -> Res<i32> {
    answer(&Value::Array(people(&Bus::system()?)?))
}

fn checked_name(name: &str) -> Res<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.contains([':', ',', '=']) || name.chars().any(char::is_control) {
        return Err("el nombre no puede estar vacío ni llevar «:», «,» o «=»".into());
    }
    Ok(name.to_owned())
}

fn valid_account(name: &str) -> bool {
    let mut c = name.chars();
    let first = c.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    first && name.len() <= 32 && c.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-".contains(c))
}

/// One line for each secret.
fn secrets() -> Res<Vec<String>> {
    Ok(stdin_text()?.lines().map(str::to_owned).collect())
}

fn good_password(p: &str) -> Res {
    match p.chars().count() {
        0 => Err("la contraseña está vacía".into()),
        1..6 => Err("la contraseña necesita al menos 6 caracteres".into()),
        n if n > 256 => Err("la contraseña es demasiado larga".into()),
        _ => Ok(()),
    }
}

/// yescrypt, with the salt and the cost that libxcrypt chooses: what `passwd` does.
fn encrypt(password: &str) -> Res<String> {
    #[link(name = "crypt")]
    unsafe extern "C" {
        fn crypt(key: *const libc::c_char, salt: *const libc::c_char) -> *const libc::c_char;
        fn crypt_gensalt(
            prefix: *const libc::c_char,
            count: libc::c_ulong,
            random: *const libc::c_char,
            n: libc::c_int,
        ) -> *const libc::c_char;
    }
    let key = CString::new(password).map_err(|_| "la contraseña lleva un carácter que no se puede usar")?;
    // SAFETY: the arguments are valid C strings; the answers are static buffers copied before the next call.
    let done = unsafe {
        let salt = crypt_gensalt(c"$y$".as_ptr(), 0, std::ptr::null(), 0);
        let done = if salt.is_null() { salt } else { crypt(key.as_ptr(), salt) };
        (!done.is_null()).then(|| CStr::from_ptr(done).to_string_lossy().into_owned())
    };
    done.filter(|d| d.starts_with("$y$")).ok_or_else(|| "no se ha podido cifrar la contraseña".into())
}

fn add(a: Args) -> Res<i32> {
    let (account, name) = (a.rest[0].as_str(), checked_name(&a.rest[1])?);
    if !valid_account(account) {
        return Err("la cuenta solo admite minúsculas sin tilde, números, «-» y «_», y empieza por una letra".into());
    }
    let taken = fs::read_to_string("/etc/passwd").unwrap_or_default();
    if taken.lines().any(|l| l.split(':').next() == Some(account)) {
        return Err(format!("ya existe la cuenta {account}"));
    }
    let password = secrets()?.into_iter().next().unwrap_or_default();
    good_password(&password)?;
    let hash = encrypt(&password)?;
    let kind = if a.flag("--admin") { "admin" } else { "standard" };
    // Not with AccountsService: its accounts are born without the groups and the shell that Umbra needs.
    admin_with(&["add-user", account, &name, kind], &hash, CHANGE)?;
    Ok(0)
}

fn remove(a: Args) -> Res<i32> {
    let name = &a.rest[0];
    if *name == me() {
        return Err("no puedes borrar la cuenta que estás usando".into());
    }
    let bus = Bus::system()?;
    let accounts = bus.object(SERVICE, ROOT);
    let (path,): (Path<'static>,) = accounts.call(SERVICE, "FindUserByName", (name.as_str(),))?;
    let id = bus.object(SERVICE, path).get::<u64>(USER, "Uid").ok_or("esa cuenta ya no existe")?;
    let busy =
        fs::read_dir("/run/user").into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy() == id.to_string());
    if busy {
        return Err("esa cuenta tiene la sesión abierta: ciérrala antes".into());
    }
    if autologin() == *name {
        admin(&["autologin", "-"])?;
    }
    accounts.call::<_, ()>(SERVICE, "DeleteUser", (id as i64, a.flag("--files")))?;
    Ok(0)
}

fn photo(a: Args) -> Res<i32> {
    let bus = Bus::system()?;
    let Some(from) = a.arg(1).map(expand) else {
        return user(&bus, &a.rest[0], |u| u.call(USER, "SetIconFile", ("",)));
    };
    let picture = image::ImageReader::open(&from)
        .and_then(image::ImageReader::with_guessed_format)
        .map_err(|e| fail(&from, e))?
        .decode()
        .map_err(|_| "el archivo no es una imagen que se pueda abrir".to_owned())?;
    // A square from the middle; the service does not accept more than 1 MB.
    let picture = picture.resize_to_fill(512, 512, image::imageops::FilterType::Lanczos3).into_rgb8();
    let file = cache().join(format!("liminal/photo-{}.jpg", std::process::id()));
    let mut bytes = std::io::Cursor::new(vec![]);
    picture.write_to(&mut bytes, image::ImageFormat::Jpeg).map_err(|e| e.to_string())?;
    write(&file, bytes.into_inner())?;
    // The service reads it as root and copies it to its folder.
    let done = user(&bus, &a.rest[0], |u| u.call(USER, "SetIconFile", (file.to_string_lossy().as_ref(),)));
    let _ = fs::remove_file(&file);
    done
}

fn password(a: Args) -> Res<i32> {
    let mut all = secrets()?;
    let new = all.pop().unwrap_or_default();
    good_password(&new)?;
    if a.rest[0] != me() {
        let hash = encrypt(&new)?;
        return user(&Bus::system()?, &a.rest[0], |u| u.call(USER, "SetPassword", (hash.as_str(), "")));
    }
    // One's own does not need an administrator, but it does need the current one: that is `passwd`.
    let old = all.pop().filter(|p| !p.is_empty()).ok_or("falta la contraseña actual")?;
    if old == new {
        return Err("la contraseña nueva es igual que la actual".into());
    }
    let mut c = std::process::Command::new("passwd");
    c.env("LC_ALL", "C").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("passwd: {e}"))?;
    let mut input = child.stdin.take().ok_or("passwd sin entrada")?;
    input.write_all(format!("{old}\n{new}\n{new}\n").as_bytes()).map_err(|e| format!("passwd: {e}"))?;
    drop(input);
    let done = {
        // It has everything it needs: if it waits for more, something is wrong.
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while child.try_wait().map_err(|e| format!("passwd: {e}"))?.is_none() {
            if std::time::Instant::now() > end {
                let _ = child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        child.wait_with_output().map_err(|e| format!("passwd: {e}"))?
    };
    if done.status.success() {
        if let Err(e) = keyring(&old, &new) {
            eprintln!("Aviso: el depósito de claves sigue con la contraseña anterior: {e}");
        }
        return Ok(0);
    }
    let why = String::from_utf8_lossy(&done.stderr).to_lowercase();
    Err(match () {
        () if why.contains("bad password") || why.contains("weak") || why.contains("too short") || why.contains("too simple") => {
            "el sistema la considera demasiado fácil: prueba con una más larga".into()
        }
        () => "la contraseña actual no es correcta".into(),
    })
}

/// In Arch `passwd` does not tell the keyring that opens with the session, which would go on asking
/// for the old password at every login. This is the call that its own password manager uses.
fn keyring(old: &str, new: &str) -> Res {
    const NAME: &str = "org.freedesktop.secrets";
    const SERVICE: &str = "org.freedesktop.Secret.Service";
    let bus = Bus::session()?;
    if bus.owner(NAME).is_none() {
        return Ok(());
    }
    let secrets = bus.object(NAME, "/org/freedesktop/secrets");
    let (login,): (Path<'static>,) = secrets.call(SERVICE, "ReadAlias", ("login",))?;
    if &*login == "/" {
        return Ok(());
    }
    let (_, session): (Variant<Box<dyn RefArg>>, Path<'static>) = secrets.call(SERVICE, "OpenSession", ("plain", Variant("")))?;
    let secret = |p: &str| (session.clone(), Vec::<u8>::new(), p.as_bytes().to_vec(), "text/plain");
    let own = "org.gnome.keyring.InternalUnsupportedGuiltRiddenInterface";
    secrets.call(own, "ChangeWithMasterPassword", (login, secret(old), secret(new)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_and_names() {
        assert!(valid_account("gonzales") && valid_account("_a-1"));
        for bad in ["", "Gonzales", "1a", "peña", "a b", "a;b", "a$b", "../a", &"a".repeat(33)] {
            assert!(!valid_account(bad), "{bad}");
        }
        assert_eq!(checked_name(" Pérez O'Higgins ").unwrap(), "Pérez O'Higgins");
        assert!(checked_name("a:b").is_err() && checked_name("a\nb").is_err() && checked_name(" ").is_err());
    }

    #[test]
    fn passwords_are_encrypted_each_time_differently() {
        let (a, b) = (encrypt("clave ficticia 26").unwrap(), encrypt("clave ficticia 26").unwrap());
        assert!(a.starts_with("$y$") && a != b);
    }
}
