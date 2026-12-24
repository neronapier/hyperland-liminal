//! What the user chose, checked as if the window had not done it.
use crate::{
    Res, boot, data,
    disks::{self, Disk},
    extras,
    layout::Layout,
    signing,
    ui::t,
};
use serde::Deserialize;

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The whole disk, and everything in it is lost.
    Erase,
    /// Only the largest space without partitions.
    Free,
    /// In the place of a partition, which is lost.
    Replace,
    /// In the space that a partition leaves when it shrinks.
    Shrink,
    /// What the user says, step by step.
    Manual,
}

#[derive(Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Op {
    Table,
    Delete {
        part: String,
    },
    Create {
        start: u64,
        size: u64,
        fs: String,
        #[serde(default)]
        mount: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        encrypt: bool,
    },
    Use {
        part: String,
        format: bool,
        #[serde(default)]
        fs: String,
        #[serde(default)]
        mount: String,
        #[serde(default)]
        label: String,
    },
}

fn btrfs() -> String {
    "btrfs".into()
}
fn limine() -> String {
    "limine".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    pub disk: String,
    /// The disk as it was shown. If it is another one now, nothing is touched.
    #[serde(default)]
    pub serial: String,
    /// A `run` without it is refused, like one with the wrong one.
    #[serde(default)]
    pub id: String,
    pub size: u64,
    pub mode: Mode,
    #[serde(default)]
    pub part: String,
    #[serde(default)]
    pub part_size: u64,
    #[serde(default)]
    pub manual: Vec<Op>,
    #[serde(default = "btrfs")]
    pub fs: String,
    #[serde(default = "limine")]
    pub bootloader: String,
    /// Keys of this computer for Secure Boot, with the board waiting for them.
    #[serde(default)]
    pub secure: bool,
    /// Password of the disk; empty for no encryption.
    #[serde(default)]
    pub encrypt: String,
    #[serde(default)]
    pub locale: String,
    /// Dates, numbers and money; empty for those of the language.
    #[serde(default)]
    pub formats: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub layout: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub password: String,
    /// Empty to leave root without a password, and so closed.
    #[serde(default)]
    pub root_password: String,
    #[serde(default)]
    pub autologin: bool,
    #[serde(default)]
    pub nvidia: bool,
    #[serde(default)]
    pub games: bool,
    #[serde(default)]
    pub packages: Vec<String>,
    /// Language of the texts for the user.
    #[serde(default)]
    #[allow(dead_code, reason = "it is read before the rest, for the errors of the rest")]
    pub lang: String,
}

fn word(s: &str, max: usize, extra: &str) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || extra.contains(c))
}

/// Being interrupted halfway, or a disk that fails, can cost everything in the partition.
fn can_shrink(disk: &str) -> Res {
    if data::on_battery() {
        return Err(t(
            "el equipo funciona con batería: enchúfalo antes de encoger una partición",
            "the computer is running on battery: plug it in before shrinking a partition",
        ));
    }
    if data::disk_healthy(disk) == Some(false) {
        return Err(t(
            &format!("{disk} avisa de que está fallando: no se encoge nada en él. Copia tus archivos cuanto antes."),
            &format!("{disk} says that it is failing: nothing is shrunk in it. Copy your files as soon as possible."),
        ));
    }
    Ok(())
}

impl Answers {
    /// Everything that does not depend on the machine.
    fn check_text(&self, taken: &[String]) -> Res {
        let err = |es: &str, en: &str| Err(t(es, en));
        if !word(&self.user, 32, "_-") || !self.user.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') {
            return err(
                "el usuario solo puede tener minúsculas sin tilde, números, «-» y «_», y empieza por letra",
                "the user name can only have unaccented lowercase letters, digits, “-” and “_”, and starts with a letter",
            );
        }
        if taken.contains(&self.user) {
            return err("ese nombre de usuario lo usa el sistema", "that user name is used by the system");
        }
        if !word(&self.hostname.to_lowercase(), 63, "-") || self.hostname.starts_with('-') || self.hostname.ends_with('-') {
            return err(
                "el nombre del equipo solo puede tener letras sin tilde, números y «-»",
                "the computer name can only have unaccented letters, digits and “-”",
            );
        }
        if self.hostname.eq_ignore_ascii_case("localhost") {
            return err("ese nombre de equipo lo usa el sistema", "that computer name is used by the system");
        }
        if self.name.chars().any(|c| c.is_control() || ":,=\\\"".contains(c)) || self.name.len() > 100 {
            return err(
                "el nombre no puede tener «:», «,», «=», «\\» ni comillas",
                "the name can't have “:”, “,”, “=”, “\\” or quotes",
            );
        }
        if self.password.is_empty() {
            return err("falta la contraseña", "the password is missing");
        }
        if [&self.password, &self.root_password].iter().any(|p| p.chars().any(char::is_control) || p.len() > 500) {
            return err(
                "la contraseña tiene caracteres que no se pueden teclear",
                "the password has characters that can't be typed",
            );
        }
        Ok(())
    }

    /// `plan` is asked before there is a user, only about the disk.
    pub fn only_disk(&self) -> bool {
        self.user.is_empty() && self.password.is_empty()
    }

    fn check_system(&self) -> Res {
        self.check_text(&data::taken_names())?;
        let locales = data::locales()?;
        for l in [&self.locale, &self.formats] {
            if !locales.contains(l) && (l == &self.locale || !l.is_empty()) {
                return Err(t(&format!("idioma desconocido: {l}"), &format!("unknown language: {l}")));
            }
        }
        let k = data::Keyboards::read()?;
        if !k.layouts.iter().any(|l| l.0 == self.layout)
            || (!self.variant.is_empty() && !k.variants.iter().any(|v| v.0 == self.layout && v.1 == self.variant))
            || (!self.model.is_empty() && !k.models.iter().any(|m| m.0 == self.model))
        {
            let k = [&*self.model, &*self.layout, &*self.variant].join(" ");
            return Err(t(&format!("teclado desconocido: {k}"), &format!("unknown keyboard: {k}")));
        }
        if !data::zone_names()?.contains(&self.zone) {
            return Err(t(&format!("zona horaria desconocida: {}", self.zone), &format!("unknown time zone: {}", self.zone)));
        }
        if let Some(p) = self.packages.iter().find(|p| !extras::GROUPS.iter().any(|g| g.key == **p)) {
            return Err(t(&format!("programas desconocidos: {p}"), &format!("unknown programs: {p}")));
        }
        Ok(())
    }

    fn check_encrypt(&self) -> Res {
        if self.encrypt.is_empty() {
            return Ok(());
        }
        if self.encrypt.chars().any(char::is_control) || self.encrypt.len() > 500 {
            return Err(t(
                "la contraseña del disco tiene caracteres que no se pueden teclear",
                "the password of the disk has characters that can't be typed",
            ));
        }
        if self.encrypt.chars().count() < 8 {
            return Err(t(
                "la contraseña del disco necesita al menos 8 caracteres",
                "the password of the disk needs at least 8 characters",
            ));
        }
        Ok(())
    }

    /// What will be done to the disk, if everything is right. Also gives all the disks.
    pub fn check(&self, only_disk: bool) -> Res<(Layout, Vec<Disk>)> {
        if !only_disk {
            self.check_system()?;
        }
        self.check_encrypt()?;
        if !data::uefi() {
            return Err(t(
                "este equipo ha arrancado en modo BIOS; Liminal OS necesita UEFI",
                "this computer has started in BIOS mode; Liminal OS needs UEFI",
            ));
        }
        if !boot::available().contains(&self.bootloader.as_str()) {
            let b = &self.bootloader;
            return Err(t(
                &format!("no se puede usar el gestor de arranque «{b}»"),
                &format!("the boot loader “{b}” can't be used"),
            ));
        }
        if !disks::ROOTS.contains(&self.fs.as_str()) || !disks::can_format(&self.fs) {
            let f = &self.fs;
            return Err(t(
                &format!("no se puede usar el sistema de archivos «{f}»"),
                &format!("the file system “{f}” can't be used"),
            ));
        }
        let all = disks::list()?;
        let layout = Layout::build(self, self.pick(&all)?)?;
        if layout.slots.iter().any(|s| s.shrunk().is_some()) {
            can_shrink(&layout.disk.path)?;
        }
        if self.secure {
            signing::check(&layout)?;
        }
        Ok((layout, all))
    }

    fn pick<'a>(&self, disks: &'a [Disk]) -> Res<&'a Disk> {
        let name = &self.disk;
        let d = disks
            .iter()
            .find(|d| d.path == *name)
            .ok_or_else(|| t(&format!("no está el disco {name}"), &format!("the disk {name} is not there")))?;
        if d.serial != self.serial || d.size != self.size || d.id != self.id {
            return Err(t(
                &format!("{name} ya no es el disco que elegiste, o ha cambiado; búscalo y elígelo de nuevo"),
                &format!("{name} is no longer the disk you chose, or it has changed; look for it and choose it again"),
            ));
        }
        if !d.blocked.is_empty() {
            return Err(t(&format!("{name} no se puede usar: {}", d.blocked), &format!("{name} can't be used: {}", d.blocked)));
        }
        Ok(d)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::disks::tests::windows;
    use serde_json::json;

    pub fn sample(change: serde_json::Value) -> Answers {
        let mut v = json!({"disk":"/dev/vdb","serial":"WINDOWS","size":120u64 << 30,"mode":"erase","locale":"es_PE.UTF-8","layout":"latam",
            "zone":"America/Lima","hostname":"mi-equipo","name":"Gonzales Alberto","user":"alberto","password":"una clave: $rara"});
        v.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn texts() {
        let ok = |v| sample(v).check_text(&["root".into(), "games".into()]).is_ok();
        assert!(ok(json!({})) && ok(json!({"hostname":"PC-1","root_password":"otra"})));
        for bad in [
            json!({"user":""}),
            json!({"user":"root"}),
            json!({"user":"games"}),
            json!({"hostname":"LocalHost"}),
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
            json!({"root_password":"a\nb"}),
        ] {
            assert!(!ok(bad.clone()), "{bad}");
        }
    }

    #[test]
    fn disk_password() {
        let ok = |p: &str| sample(json!({ "encrypt": p })).check_encrypt().is_ok();
        assert!(ok("") && ok("ocho o más") && !ok("corta") && !ok("ocho o más\n"));
    }

    #[test]
    fn same_disk() {
        let disk = |serial: &str, blocked: &str| {
            vec![Disk { serial: serial.into(), size: 500 << 30, path: "/dev/sda".into(), blocked: blocked.into(), ..windows() }]
        };
        let a = sample(json!({"disk":"/dev/sda","serial":"X1","id":windows().id,"size":500u64 << 30}));
        assert!(a.pick(&disk("X1", "")).is_ok());
        let mut twin = disk("X1", "");
        twin[0].id = "otro".into();
        assert!(a.pick(&twin).is_err());
        assert!(a.pick(&disk("X2", "")).is_err());
        assert!(a.pick(&disk("X1", "está en uso")).is_err());
        assert!(a.pick(&[]).is_err());
    }

    #[test]
    fn contract() {
        // Before there is a user, only the disk is given.
        let v = json!({"disk":"/dev/sda","serial":"","size":1,"mode":"free","lang":"en"});
        assert!(serde_json::from_value::<Answers>(v).is_ok_and(|a| a.only_disk() && a.bootloader == "limine" && a.fs == "btrfs"));
        for bad in [
            json!({"disk":"/dev/sda","size":-1,"mode":"free"}),
            json!({"disk":"/dev/sda","size":1,"mode":"format"}),
            json!({"op":1}),
        ] {
            assert!(serde_json::from_value::<Answers>(bad).is_err());
        }
        assert!(
            serde_json::from_value::<Op>(
                json!({"op":"use","part":"/dev/sda1","format":false,"fs":"fat32","mount":"/boot","label":""})
            )
            .is_ok()
        );
        assert!(serde_json::from_value::<Op>(json!({"op":"create","start":-5,"size":1,"fs":"btrfs"})).is_err());
    }
}
