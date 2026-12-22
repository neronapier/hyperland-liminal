//! What the user chose, checked as if the window had not done it.
use crate::{
    Res, data,
    disks::{self, Disk},
};
use serde::Deserialize;

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The whole disk, and everything in it is lost.
    Erase,
    /// Only the space without partitions.
    Free,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    pub disk: String,
    /// The disk as it was shown. If it is another one now, nothing is touched.
    pub serial: String,
    pub size: u64,
    pub mode: Mode,
    /// Password of the disk; empty for no encryption.
    #[serde(default)]
    pub encrypt: String,
    pub locale: String,
    pub layout: String,
    pub zone: String,
    pub hostname: String,
    #[serde(default)]
    pub name: String,
    pub user: String,
    pub password: String,
    #[serde(default)]
    pub autologin: bool,
}

fn word(s: &str, max: usize, extra: &str) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || extra.contains(c))
}

impl Answers {
    /// Everything that does not depend on the machine.
    fn check_text(&self, taken: &str) -> Res {
        let err = |m: &str| Err(m.to_owned());
        if !word(&self.user, 32, "_-") || !self.user.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') {
            return err("el usuario solo puede tener minúsculas sin tilde, números, «-» y «_», y empieza por letra");
        }
        if taken.lines().any(|l| l.split(':').next() == Some(&self.user)) {
            return err("ese nombre de usuario lo usa el sistema");
        }
        if !word(&self.hostname.to_lowercase(), 63, "-") || self.hostname.starts_with('-') || self.hostname.ends_with('-') {
            return err("el nombre del equipo solo puede tener letras sin tilde, números y «-»");
        }
        if self.name.chars().any(|c| c.is_control() || ":,=\\\"".contains(c)) || self.name.len() > 100 {
            return err("el nombre no puede tener «:», «,», «=», «\\» ni comillas");
        }
        if self.password.is_empty() {
            return err("falta la contraseña");
        }
        if [&self.password, &self.encrypt].iter().any(|p| p.chars().any(char::is_control) || p.len() > 500) {
            return err("la contraseña tiene caracteres que no se pueden teclear");
        }
        if !self.encrypt.is_empty() && self.encrypt.chars().count() < 8 {
            return err("la contraseña del disco necesita al menos 8 caracteres");
        }
        Ok(())
    }

    /// The disk, if everything is right.
    pub fn check(&self) -> Res<Disk> {
        // Those of the live system will not be in the installed one.
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let passwd: String = passwd.lines().filter(|l| !l.starts_with("liminal:")).map(|l| format!("{l}\n")).collect();
        self.check_text(&passwd)?;
        if !data::locales()?.contains(&self.locale) {
            return Err(format!("idioma desconocido: {}", self.locale));
        }
        if !data::layouts()?.iter().any(|l| l.0 == self.layout) {
            return Err(format!("teclado desconocido: {}", self.layout));
        }
        if !data::zones()?.contains(&self.zone) {
            return Err(format!("zona horaria desconocida: {}", self.zone));
        }
        if !data::uefi() {
            return Err("este equipo ha arrancado en modo BIOS; Liminal OS necesita UEFI".into());
        }
        self.pick(disks::list()?)
    }

    fn pick(&self, disks: Vec<Disk>) -> Res<Disk> {
        let d = disks.into_iter().find(|d| d.path == self.disk).ok_or(format!("no está el disco {}", self.disk))?;
        if d.serial != self.serial || d.size != self.size {
            return Err(format!("{} ya no es el disco que elegiste; vuelve a elegirlo", self.disk));
        }
        if !d.blocked.is_empty() {
            return Err(format!("{} no se puede usar: {}", d.path, d.blocked));
        }
        if self.mode == Mode::Free && d.free < disks::MIN {
            return Err(format!("en {} no hay 20 GiB seguidos sin particiones", d.path));
        }
        Ok(d)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn sample(change: serde_json::Value) -> Answers {
        let mut v = json!({"disk":"/dev/sda","serial":"X1","size":500u64 << 30,"mode":"erase","locale":"es_PE.UTF-8","layout":"latam",
            "zone":"America/Lima","hostname":"mi-equipo","name":"Gonzales Alberto","user":"alberto","password":"una clave: $rara"});
        v.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn texts() {
        let ok = |v| sample(v).check_text("root:x:0:0::/root:/bin/sh\n").is_ok();
        assert!(ok(json!({})) && ok(json!({"hostname":"PC-1","encrypt":"ocho o más"})));
        for bad in [
            json!({"user":""}),
            json!({"user":"root"}),
            json!({"user":"Alberto"}),
            json!({"user":"1a"}),
            json!({"user":"-a"}),
            json!({"user":"a b"}),
            json!({"user":"a;b"}),
            json!({"hostname":"a.b/c"}),
            json!({"hostname":"-a"}),
            json!({"hostname":""}),
            json!({"name":"a:b"}),
            json!({"name":"a\nb"}),
            json!({"password":""}),
            json!({"password":"a\nroot:b"}),
            json!({"encrypt":"corta"}),
        ] {
            assert!(!ok(bad.clone()), "{bad}");
        }
    }

    #[test]
    fn same_disk() {
        let disk = |serial: &str, blocked: &str, free| Disk {
            path: "/dev/sda".into(),
            model: String::new(),
            serial: serial.into(),
            size: 500 << 30,
            removable: false,
            parts: vec![],
            free,
            blocked: blocked.into(),
        };
        let a = sample(json!({}));
        assert!(a.pick(vec![disk("X1", "", 0)]).is_ok());
        assert!(a.pick(vec![disk("X2", "", 0)]).is_err());
        assert!(a.pick(vec![disk("X1", "está en uso", 0)]).is_err());
        assert!(a.pick(vec![]).is_err());
        let f = sample(json!({"mode":"free"}));
        assert!(f.pick(vec![disk("X1", "", 5 << 30)]).is_err());
        assert!(f.pick(vec![disk("X1", "", 50 << 30)]).is_ok());
    }
}
