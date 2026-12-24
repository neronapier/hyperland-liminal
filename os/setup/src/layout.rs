//! What each mode does to the partitions, worked out before touching anything. `plan` shows it and `run` applies this and nothing else.
use crate::{
    Res,
    answers::{Answers, Mode, Op},
    disks::{self, Disk, ESP, ESP_TYPE, MIB, MIN, Part, holes},
    ui::{fs_name, gib, t},
};
use serde_json::{Value, json};

const ROOT_TYPE: &str = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
const LINUX_TYPE: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";
const SWAP_TYPE: &str = "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F";
const DATA_TYPE: &str = "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7";
/// The kernel, its images and the boot loader.
const MIN_BOOT: u64 = 300 * MIB;
const MIN_CACHE: u64 = 4 << 30;
const EFI_NAME: &str = "Liminal EFI";
const FOLDERS: [&str; 3] = ["/boot", "/efi", "/boot/efi"];

/// What a partition will be for.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Use {
    pub fs: String,
    /// Empty if it is only formatted; `swap` for that.
    pub mount: String,
    pub label: String,
    pub encrypt: bool,
    pub format: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub path: String,
    pub start: u64,
    pub size: u64,
    /// The end of its line in the table: type, identifier, name and attributes.
    pub rest: String,
    /// What is there now; None if it is created.
    pub old: Option<Part>,
    pub used: Option<Use>,
}

impl Use {
    /// Type and name of its partition in the table.
    fn kind(&self) -> (&'static str, &'static str) {
        match self.fs.as_str() {
            "fat32" if FOLDERS.contains(&self.mount.as_str()) => (ESP_TYPE, EFI_NAME),
            "fat32" => (DATA_TYPE, ""),
            "swap" => (SWAP_TYPE, "Liminal swap"),
            _ if self.mount == "/" => (ROOT_TYPE, "Liminal OS"),
            _ => (LINUX_TYPE, ""),
        }
    }
}

impl Slot {
    pub fn shrunk(&self) -> Option<u64> {
        self.old.as_ref().map(|o| o.size).filter(|s| *s > self.size)
    }
    pub fn formats(&self) -> bool {
        self.used.as_ref().is_some_and(|u| u.format)
    }
    /// The boot partition, now `b`, that an installation of ours created just before `root` and that starts nothing: it was cut
    /// before ending, or the system it names is gone.
    fn left_behind(&self, b: &Part, root: &Part, all: &[Part]) -> bool {
        let gone = |id: &String| !all.iter().any(|p| p.uuid.eq_ignore_ascii_case(id));
        self.rest.contains(&format!("name=\"{EFI_NAME}\""))
            && self.start + self.size == root.start
            && (b.fs.is_empty() || b.found.unfinished || b.found.starts.as_ref().is_some_and(gone))
    }
}

#[derive(Debug, Clone)]
pub struct Layout {
    pub disk: Disk,
    /// The whole table is new, and nothing in the disk survives.
    pub fresh: bool,
    pub slots: Vec<Slot>,
    pub deleted: Vec<Part>,
}

fn device(disk: &str, n: usize) -> String {
    let p = if disk.ends_with(|c: char| c.is_ascii_digit()) { "p" } else { "" };
    format!("{disk}{p}{n}")
}

fn new_id() -> Res<String> {
    let id = std::fs::read_to_string("/proc/sys/kernel/random/uuid").map_err(|e| e.to_string())?;
    Ok(id.trim().to_uppercase())
}

fn root_use(a: &Answers) -> Use {
    Use { fs: a.fs.clone(), mount: "/".into(), label: "liminal".into(), encrypt: !a.encrypt.is_empty(), format: true }
}

fn esp_use() -> Use {
    Use { fs: "fat32".into(), mount: "/boot".into(), label: "LIMINAL".into(), encrypt: false, format: true }
}

fn small(size: u64) -> String {
    if size == 0 {
        return t(
            "no hay espacio sin particiones; Liminal OS necesita 20 GiB seguidos",
            "there is no space without partitions; Liminal OS needs 20 GiB in one piece",
        );
    }
    t(
        &format!("ahí caben {} y Liminal OS necesita 20 GiB", gib(size)),
        &format!("there is room for {} and Liminal OS needs 20 GiB", gib(size)),
    )
}

impl Layout {
    pub fn build(a: &Answers, disk: &Disk) -> Res<Layout> {
        let mut l = Layout { disk: disk.clone(), fresh: false, slots: vec![], deleted: vec![] };
        for r in &disk.layout.rows {
            let old = disk.parts.iter().find(|p| p.path == r.path).cloned();
            l.slots.push(Slot { path: r.path.clone(), start: r.start, size: r.size, rest: r.rest.clone(), old, used: None });
        }
        match a.mode {
            Mode::Erase => {
                l.clear();
                let (start, size) = l.largest()?;
                l.system(a, start, size)?;
            }
            Mode::Free => {
                l.needs_gpt()?;
                let (start, size) = l.largest()?;
                l.system(a, start, size)?;
            }
            Mode::Replace => {
                l.needs_gpt()?;
                let old = l.delete(&a.part)?;
                let end = (old.start + old.size) / MIB * MIB;
                let start = old.start.next_multiple_of(MIB);
                let size = end.saturating_sub(start);
                // The boot partition of what is replaced is no use to anyone, and it could be the first one that the computer finds.
                let useless = |s: &Slot| s.old.as_ref().is_some_and(|b| b.started(&old) || s.left_behind(b, &old, &disk.parts));
                match l.slots.iter_mut().find(|s| s.size >= ESP - 2 * MIB && useless(s)) {
                    Some(boot) if size >= MIN - 2 * MIB => {
                        boot.used = Some(esp_use());
                        l.create(start, size, root_use(a))?;
                    }
                    _ => l.system(a, start, size)?,
                }
            }
            Mode::Shrink => {
                l.needs_gpt()?;
                let start = l.shrink(&a.part, a.part_size)?;
                let hole = l.holes().into_iter().find(|h| h.0 == start).ok_or_else(|| small(0))?;
                l.system(a, hole.0, hole.1)?;
            }
            Mode::Manual => l.manual(&a.manual)?,
        }
        l.check(a)?;
        Ok(l)
    }

    fn needs_gpt(&self) -> Res {
        let odd = |r: &disks::Row| disks::WINDOWS_VOLUMES.contains(&r.field("type").to_uppercase().as_str());
        if !self.fresh && self.disk.layout.rows.iter().any(odd) {
            return Err(t(
                &format!(
                    "{} usa discos dinámicos o espacios de almacenamiento de Windows: solo se puede borrar entero",
                    self.disk.path
                ),
                &format!("{} uses dynamic disks or storage spaces of Windows: it can only be erased", self.disk.path),
            ));
        }
        if self.fresh || self.disk.table == "gpt" {
            return Ok(());
        }
        Err(t(
            &format!("{} no tiene una tabla de particiones GPT: hay que borrarlo entero o crear una tabla nueva", self.disk.path),
            &format!("{} has no GPT partition table: erase it or create a new table", self.disk.path),
        ))
    }

    fn clear(&mut self) {
        self.fresh = true;
        self.slots.clear();
        self.deleted = self.disk.parts.iter().filter(|p| !p.path.is_empty()).cloned().collect();
    }

    /// The first and last usable bytes.
    fn limits(&self) -> (u64, u64) {
        // The copy of the table at the end takes less than this with any sector size.
        if self.fresh {
            (MIB, (self.disk.size / MIB).saturating_sub(1) * MIB)
        } else {
            (self.disk.layout.first, self.disk.layout.end)
        }
    }

    fn holes(&self) -> Vec<(u64, u64)> {
        let (first, end) = self.limits();
        holes(first, end, self.slots.iter().map(|s| (s.start, s.size)))
    }

    fn largest(&self) -> Res<(u64, u64)> {
        self.holes().into_iter().max_by_key(|h| h.1).ok_or_else(|| small(0))
    }

    fn missing(path: &str) -> String {
        t(&format!("no está la partición {path}"), &format!("there is no partition {path}"))
    }

    fn delete(&mut self, path: &str) -> Res<Part> {
        let at = self.slots.iter().position(|s| s.path == path && s.old.is_some()).ok_or_else(|| Self::missing(path))?;
        let slot = self.slots.remove(at);
        let old = slot.old.unwrap_or_default();
        self.deleted.push(old.clone());
        Ok(old)
    }

    /// Returns where the freed space starts.
    fn shrink(&mut self, path: &str, size: u64) -> Res<u64> {
        let slot = self.slots.iter_mut().find(|s| s.path == path).ok_or_else(|| Self::missing(path))?;
        let old = slot.old.clone().unwrap_or_default();
        if old.found.min_size == 0 {
            let why = &old.found.why;
            return Err(t(&format!("no se puede encoger {path}. {why}"), &format!("{path} can't be shrunk. {why}")));
        }
        let end = slot.start.checked_add(size).ok_or_else(|| small(0))? / MIB * MIB;
        let size = end.saturating_sub(slot.start);
        if size < old.found.min_size || size >= slot.size {
            return Err(t(
                &format!("{path} puede quedar entre {} y {}", gib(old.found.min_size), gib(old.size)),
                &format!("{path} can be left between {} and {}", gib(old.found.min_size), gib(old.size)),
            ));
        }
        slot.size = size;
        Ok(end)
    }

    /// The two partitions of the automatic modes.
    fn system(&mut self, a: &Answers, start: u64, size: u64) -> Res {
        if size < MIN - 2 * MIB {
            return Err(small(size));
        }
        self.create(start, ESP, esp_use())?;
        self.create(start + ESP, size - ESP, root_use(a))
    }

    fn create(&mut self, start: u64, size: u64, used: Use) -> Res {
        let bad = || t("esa partición no cabe en el espacio libre", "that partition does not fit in the free space");
        // The table takes the first MiB and the last one, which who only looks at the size of the disk does not know.
        let last = self.limits().1;
        let end = start.checked_add(size).ok_or_else(bad)?;
        let end = if end > last && end - last <= 2 * MIB { last } else { end } / MIB * MIB;
        let start = start.max(MIB).checked_next_multiple_of(MIB).ok_or_else(bad)?;
        let size = end.checked_sub(start).filter(|s| *s >= 8 * MIB).ok_or_else(bad)?;
        if !self.holes().iter().any(|h| start >= h.0 && end <= h.0 + h.1) {
            return Err(bad());
        }
        // A number that has not been used: the same name for two different partitions would confuse.
        let taken = |n: usize| {
            let p = device(&self.disk.path, n);
            self.slots.iter().any(|s| s.path == p) || (!self.fresh && self.deleted.iter().any(|d| d.path == p))
        };
        let n = (1..=128)
            .find(|n| !taken(*n))
            .ok_or_else(|| t("la tabla no admite más particiones", "the table can't hold more partitions"))?;
        let (kind, name) = used.kind();
        let mut rest = format!("type={kind}, uuid={}", new_id()?);
        if !name.is_empty() {
            rest += &format!(", name=\"{name}\"");
        }
        self.slots.push(Slot { path: device(&self.disk.path, n), start, size, rest, old: None, used: Some(used) });
        Ok(())
    }

    fn manual(&mut self, ops: &[Op]) -> Res {
        for (i, op) in ops.iter().enumerate() {
            match op {
                Op::Table if i > 0 => {
                    return Err(t("la tabla nueva va antes que todo lo demás", "the new table goes before everything else"));
                }
                Op::Table => self.clear(),
                Op::Delete { part } => {
                    self.needs_gpt()?;
                    if self.slots.iter().any(|s| s.path == *part && s.used.is_some()) {
                        return Err(t(
                            &format!("{part} se usa y se borra a la vez"),
                            &format!("{part} is both used and deleted"),
                        ));
                    }
                    self.delete(part)?;
                }
                Op::Create { start, size, fs, mount, label, encrypt } => {
                    self.needs_gpt()?;
                    let used =
                        Use { fs: fs.clone(), mount: mount.clone(), label: label.clone(), encrypt: *encrypt, format: true };
                    self.create(*start, *size, used)?;
                }
                Op::Use { part, format, fs, mount, label } => {
                    self.needs_gpt()?;
                    let slot = self
                        .slots
                        .iter_mut()
                        .find(|s| s.path == *part && s.old.is_some() && s.used.is_none())
                        .ok_or_else(|| Self::missing(part))?;
                    let now = slot.old.as_ref().map(|o| o.fs.clone()).unwrap_or_default();
                    if !*format && mount.is_empty() {
                        continue;
                    }
                    let fs = if *format { fs.clone() } else { now };
                    let used = Use { fs, mount: mount.clone(), label: label.clone(), encrypt: false, format: *format };
                    // The firmware looks for the loader by the type, and Windows offers to format what has its own and it can't read.
                    let (kind, now) = (used.kind().0, slot.kind());
                    if (used.format || kind == ESP_TYPE) && kind != now {
                        slot.rest = slot.rest.replacen(&format!("type={now}"), &format!("type={kind}"), 1);
                    }
                    slot.used = Some(used);
                }
            }
        }
        Ok(())
    }

    /// The partitions that the new system will use.
    pub fn uses(&self) -> impl Iterator<Item = (&Slot, &Use)> {
        self.slots.iter().filter_map(|s| Some((s, s.used.as_ref()?)))
    }

    pub fn at(&self, mount: &str) -> Option<(&Slot, &Use)> {
        self.uses().find(|(_, u)| u.mount == mount)
    }

    /// Where the boot loader goes.
    pub fn esp(&self) -> Option<(&Slot, &Use)> {
        FOLDERS.iter().find_map(|m| self.at(m).filter(|(_, u)| u.fs == "fat32"))
    }

    /// What applies to every mode, but that only a manual one can get wrong.
    fn check(&self, a: &Answers) -> Res {
        let err = |es: &str, en: &str| Err(t(es, en));
        let mut seen = vec![];
        for (s, u) in self.uses() {
            let p = &s.path;
            let min = match u.fs.as_str() {
                "btrfs" => 256 * MIB,
                "xfs" | "f2fs" => 512 * MIB,
                "ext2" | "ext3" | "ext4" => 32 * MIB,
                "fat32" => 34 * MIB,
                "swap" => 8 * MIB,
                f => return err(&format!("no se puede usar {p} con «{f}»"), &format!("{p} can't be used with “{f}”")),
            };
            if u.format && s.size < min {
                return err(
                    &format!("{p} es demasiado pequeña para {}: necesita {}", fs_name(&u.fs), gib(min)),
                    &format!("{p} is too small for {}: it needs {}", fs_name(&u.fs), gib(min)),
                );
            }
            if u.format && u.fs != "swap" && !disks::can_format(&u.fs) {
                return err(
                    &format!("falta el programa para crear {}", fs_name(&u.fs)),
                    &format!("the program to create {} is missing", fs_name(&u.fs)),
                );
            }
            let longest = match u.fs.as_str() {
                "fat32" => 11,
                "xfs" => 12,
                "swap" => 15,
                "ext2" | "ext3" | "ext4" => 16,
                _ => 100,
            };
            let odd = |c: char| {
                c.is_control() || "\"\\/".contains(c) || (u.fs == "fat32" && (!c.is_ascii() || "*?.,;:|+=<>[]".contains(c)))
            };
            if u.label.len() > longest || u.label.starts_with('-') || u.label.chars().any(odd) {
                return err(
                    &format!("la etiqueta de {p} no vale para {}: como mucho {longest} letras, sin signos", fs_name(&u.fs)),
                    &format!("the label of {p} is not valid for {}: at most {longest} letters, without symbols", fs_name(&u.fs)),
                );
            }
            if (u.fs == "swap") != (u.mount == "swap") && !u.mount.is_empty() {
                return err("la memoria de intercambio se monta como «swap»", "swap space is mounted as “swap”");
            }
            if u.mount.is_empty() || u.mount == "swap" {
                continue;
            }
            check_folder(u, s.size)?;
            if seen.contains(&&u.mount) {
                return err(
                    &format!("hay dos particiones para {}", u.mount),
                    &format!("there are two partitions for {}", u.mount),
                );
            }
            seen.push(&u.mount);
        }
        if self.uses().any(|(_, u)| u.encrypt) && a.encrypt.is_empty() {
            return err("falta la contraseña del disco", "the password of the disk is missing");
        }

        let Some((root, used)) = self.at("/") else {
            return err(
                "falta la partición del sistema: una montada en «/»",
                "the system partition is missing: one mounted on “/”",
            );
        };
        if !used.format || !disks::ROOTS.contains(&used.fs.as_str()) {
            return err(
                "la partición del sistema se tiene que formatear con Btrfs, ext4, XFS o F2FS",
                "the system partition must be formatted with Btrfs, ext4, XFS or F2FS",
            );
        }
        if root.size < MIN - 2 * ESP {
            return Err(small(root.size));
        }
        self.check_boot(a)
    }

    fn check_boot(&self, a: &Answers) -> Res {
        let err = |es: &str, en: &str| Err(t(es, en));
        let grub = a.bootloader == "grub";
        let Some((esp, used)) = self.esp() else {
            return if grub {
                err(
                    "falta la partición de arranque: una FAT32 en «/boot», «/efi» o «/boot/efi»",
                    "the boot partition is missing: a FAT32 one on “/boot”, “/efi” or “/boot/efi”",
                )
            } else {
                err(
                    "falta la partición de arranque: una FAT32 en «/boot»",
                    "the boot partition is missing: a FAT32 one on “/boot”",
                )
            };
        };
        if used.encrypt {
            return err("la partición de arranque no se puede cifrar", "the boot partition can't be encrypted");
        }
        // With the same names, one of the two systems would be left without a kernel or without a menu.
        let writes = |p: &str| match p {
            "vmlinuz-linux" | "initramfs-linux.img" => used.mount == "/boot",
            "grub" => grub && used.mount == "/boot",
            "liminal" => a.bootloader == "limine",
            "EFI/liminal" => true,
            _ => a.bootloader == "systemd-boot",
        };
        let taken = esp.old.as_ref().and_then(|o| o.found.taken.iter().find(|p| writes(p)));
        if let Some(file) = taken.filter(|_| !used.format) {
            let p = &esp.path;
            return err(
                &format!(
                    "{p} ya tiene el arranque de otro Linux («{file}»), y se perdería. Formatéala si ya no lo usas; si no, crea otra partición y deja esta como está."
                ),
                &format!(
                    "{p} already has the boot files of another Linux (“{file}”), and they would be lost. Format it if you no longer use it; if you do, create another partition and leave this as it is."
                ),
            );
        }
        if used.mount == "/boot" {
            if esp.size < MIN_BOOT {
                return err(
                    &format!("{} es pequeña para el arranque: hacen falta 300 MiB. Crea otra y deja esta como está.", esp.path),
                    &format!(
                        "{} is too small to boot from: 300 MiB are needed. Create another one and leave this as it is.",
                        esp.path
                    ),
                );
            }
            if !used.format && esp.old.as_ref().is_some_and(|o| o.found.room < MIN_BOOT * 2 / 3) {
                return err(
                    &format!("en {} no quedan 200 MiB libres para el arranque", esp.path),
                    &format!("{} does not have 200 MiB free to boot from", esp.path),
                );
            }
            return Ok(());
        }
        if !grub {
            return err(
                "con este gestor, la partición de arranque se monta en «/boot»",
                "with this boot loader, the boot partition is mounted on “/boot”",
            );
        }
        // The kernel is then in a Linux partition, that GRUB has to be able to read.
        let (slot, holder) = self.at("/boot").or_else(|| self.at("/")).unwrap_or((esp, used));
        if holder.encrypt || !["btrfs", "ext2", "ext3", "ext4"].contains(&holder.fs.as_str()) {
            return err(
                "GRUB no puede leer el núcleo ahí: monta la partición de arranque en «/boot»",
                "GRUB can't read the kernel there: mount the boot partition on “/boot”",
            );
        }
        if holder.mount == "/boot" && slot.size < MIN_BOOT {
            return err("«/boot» necesita 300 MiB", "“/boot” needs 300 MiB");
        }
        Ok(())
    }

    /// For `sfdisk`: the whole table, with the lines of what does not change as they were.
    pub fn script(&self) -> Res<String> {
        let sector = if self.fresh { crate::partition::sector(&self.disk.path)? } else { self.disk.layout.sector };
        self.script_with(sector)
    }

    fn script_with(&self, sector: u64) -> Res<String> {
        let mut s = if self.fresh { "label: gpt\nunit: sectors\n".into() } else { self.disk.layout.header.join("\n") + "\n" };
        for p in &self.slots {
            if p.start % sector != 0 || p.size % sector != 0 {
                return Err(t("una partición no cae en un sector entero", "a partition does not start at a whole sector"));
            }
            s += &format!("{} : start={}, size={}, {}\n", p.path, p.start / sector, p.size / sector, p.rest);
        }
        Ok(s)
    }

    /// The parts of the disk once it is done, as `data` gives them plus `mount`, `new`, `encrypt` and, in the
    /// created ones, the `order` in which they were.
    pub fn after(&self) -> Vec<Value> {
        let created: Vec<u64> = self.slots.iter().filter(|s| s.old.is_none()).map(|s| s.start).collect();
        let mut v: Vec<(Part, Use)> = self
            .slots
            .iter()
            .map(|s| {
                let u = s.used.clone().unwrap_or_default();
                let mut p = s.old.clone().unwrap_or_default();
                if u.format {
                    p = Part { fs: u.fs.clone(), label: u.label.clone(), ..Part::default() };
                    if u.mount == "/" {
                        p.found.os = "Liminal OS".into();
                    }
                }
                (Part { path: s.path.clone(), start: s.start, size: s.size, ..p }, u)
            })
            .collect();
        v.extend(self.holes().into_iter().map(|(s, z)| (disks::hole(s, z), Use::default())));
        v.sort_by_key(|p| p.0.start);
        v.into_iter()
            .map(|(p, u)| {
                let mut j = json!(p);
                (j["mount"], j["new"], j["encrypt"]) = (json!(u.mount), json!(u.format), json!(u.encrypt));
                if let Some(i) = created.iter().position(|&s| s == p.start) {
                    j["order"] = json!(i + 1);
                }
                j
            })
            .collect()
    }

    /// What will be done, in the order it is done.
    pub fn steps(&self) -> Vec<String> {
        let mut v = vec![];
        let d = &self.disk;
        let name = |p: &Part| {
            let inside = [&*p.found.os, &*p.label, fs_name(&p.fs)].into_iter().find(|s| !s.is_empty());
            inside.map_or(format!("{} ({})", p.path, gib(p.size)), |i| format!("{} ({i}, {})", p.path, gib(p.size)))
        };
        if self.fresh {
            // Virtual disks and some cards do not say their model.
            let name = if d.model.is_empty() { d.path.clone() } else { format!("{} ({})", d.model, d.path) };
            v.push(t(
                &format!("Borrar entero el disco {name}, de {}", gib(d.size)),
                &format!("Erase the whole disk {name}, of {}", gib(d.size)),
            ));
        }
        for p in self.deleted.iter().filter(|_| !self.fresh) {
            v.push(t(&format!("Borrar {} con todo su contenido", name(p)), &format!("Delete {} and everything in it", name(p))));
        }
        for s in &self.slots {
            let Some(old) = s.old.as_ref().filter(|_| s.shrunk().is_some()).map(name) else { continue };
            v.push(t(
                &format!("Encoger {old} a {}, sin borrar sus archivos", gib(s.size)),
                &format!("Shrink {old} to {}, keeping its files", gib(s.size)),
            ));
        }
        for (s, u) in self.uses() {
            let (p, size, fs) = (&s.path, gib(s.size), fs_name(&u.fs));
            let (es, en) = match u.mount.as_str() {
                "" => (String::new(), String::new()),
                "/" => (" para el sistema".into(), " for the system".into()),
                m if FOLDERS.contains(&m) => (" para el arranque".into(), " for booting".into()),
                "swap" => (" para la memoria de intercambio".into(), " for swap space".into()),
                m => (format!(" para {m}"), format!(" for {m}")),
            };
            let (ces, cen) = if u.encrypt { (", cifrada", ", encrypted") } else { ("", "") };
            v.push(match (&s.old, u.format) {
                (None, _) => t(&format!("Crear {p} ({fs}, {size}{ces}){es}"), &format!("Create {p} ({fs}, {size}{cen}){en}")),
                (Some(o), true) => t(
                    &format!("Formatear {} como {fs}{es}: se pierde su contenido", name(o)),
                    &format!("Format {} as {fs}{en}: its contents are lost", name(o)),
                ),
                (Some(o), false) => {
                    t(&format!("Usar {}{es}, sin borrar nada", name(o)), &format!("Use {}{en}, erasing nothing", name(o)))
                }
            });
        }
        v
    }

    /// `all` are the disks of the computer: what is erased here can be what starts a system that is in another.
    /// The systems of any disk that go on being there.
    pub fn others(&self, all: &[Disk]) -> Vec<String> {
        let gone = |p: &&Part| {
            self.deleted.iter().any(|d| d.path == p.path) || self.slots.iter().any(|s| s.path == p.path && s.formats())
        };
        let left = all.iter().filter(|d| !(self.fresh && d.path == self.disk.path)).flat_map(|d| &d.parts);
        let mut names: Vec<String> = left.filter(|p| !p.found.os.is_empty() && !gone(p)).map(|p| p.found.os.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn warnings(&self, all: &[Disk]) -> Vec<String> {
        let mut v = vec![];
        let lost: Vec<&Part> =
            self.deleted.iter().chain(self.slots.iter().filter(|s| s.formats()).filter_map(|s| s.old.as_ref())).collect();
        let mut systems: Vec<&str> = lost.iter().map(|p| p.found.os.as_str()).filter(|o| !o.is_empty()).collect();
        systems.dedup();
        if !systems.is_empty() {
            let s = systems.join(", ");
            v.push(t(&format!("Se borra {s} con todos sus archivos."), &format!("{s} and all its files will be erased.")));
        }
        let left = || all.iter().flat_map(|d| &d.parts).filter(|p| !lost.iter().any(|l| l.path == p.path));
        let windows = |p: &Part| p.found.os.starts_with("Windows");
        if lost.iter().any(|p| p.found.windows_boot) && (!self.fresh || left().any(windows)) {
            v.push(t(
                "Se borra el arranque de Windows: Windows no podrá arrancar.",
                "The boot files of Windows are erased: Windows will not start.",
            ));
        }
        let needed = |p: &Part| {
            p.found.boots && !p.found.unfinished && p.found.os.is_empty() && !self.deleted.iter().any(|d| p.started(d))
        };
        if lost.iter().any(|p| needed(p)) {
            let closed = |p: &Part| ["crypto_LUKS", "LVM2_member"].contains(&p.fs.as_str());
            let others = left().filter(|p| closed(p) || (!p.found.os.is_empty() && !windows(p)));
            let others: Vec<String> = others
                .map(|p| format!("{} ({})", p.path, if p.found.os.is_empty() { fs_name(&p.fs) } else { &p.found.os }))
                .collect();
            if !others.is_empty() {
                let s = others.join(", ");
                v.push(t(
                    &format!("Se borran archivos de arranque de los que puede depender {s}: quizá no vuelva a arrancar."),
                    &format!("Boot files that {s} may need are erased: it might not start again."),
                ));
            }
        }
        for p in lost.iter().filter(|p| p.found.piece) {
            let (p, fs) = (&p.path, fs_name(&p.fs));
            v.push(t(
                &format!(
                    "{p} forma parte de un volumen {fs} que puede ocupar otros discos: se perderá lo que haya en todos ellos."
                ),
                &format!("{p} is part of a {fs} volume that can take other disks: what is in all of them will be lost."),
            ));
        }
        if lost.iter().any(|p| p.path == self.disk.path) {
            v.push(t(
                "El disco no tiene particiones, pero no está vacío: se borra lo que contiene.",
                "The disk has no partitions, but it is not empty: what it holds is erased.",
            ));
        }
        if left().any(|p| p.fs == "BitLocker") {
            v.push(t(
                "Windows está cifrado con BitLocker: guarda antes su clave de recuperación, porque puede pedírtela al arrancar.",
                "Windows is encrypted with BitLocker: save its recovery key first, because it may ask for it when starting.",
            ));
        }
        for s in self.slots.iter().filter(|s| s.shrunk().is_some()) {
            v.push(t(
                &format!(
                    "Haz antes una copia de lo importante de {}: si se va la luz mientras se encoge, se puede perder todo lo que contiene.",
                    s.path
                ),
                &format!("Back up what matters in {} first: if the power fails while it is being shrunk, everything in it can be lost.", s.path),
            ));
            if s.old.as_ref().is_some_and(|o| o.fs == "ntfs") {
                v.push(t(
                    "La próxima vez que arranque, Windows revisará su disco. Es normal.",
                    "The next time it starts, Windows will check its disk. This is normal.",
                ));
            }
        }
        if self.at("/").is_some_and(|(_, u)| u.encrypt) {
            let open =
                self.uses().filter(|(_, u)| !u.encrypt && !["", "/", "/boot", "/efi", "/boot/efi"].contains(&u.mount.as_str()));
            let open: Vec<&str> = open.map(|(_, u)| u.mount.as_str()).collect();
            if !open.is_empty() {
                let name = |swap: &str| open.iter().map(|m| if *m == "swap" { swap } else { m }).collect::<Vec<_>>().join(", ");
                v.push(t(
                    &format!("Solo se cifra el sistema. Queda sin cifrar: {}.", name("el intercambio")),
                    &format!("Only the system is encrypted. Not encrypted: {}.", name("swap")),
                ));
            }
        }
        if self.uses().any(|(_, u)| u.encrypt) {
            v.push(t(
                "Al terminar verás una clave de recuperación del disco. Sin ella ni la contraseña, tus archivos no se pueden recuperar.",
                "At the end you will see a recovery key for the disk. Without it or the password, your files cannot be recovered.",
            ));
        }
        if let Some((_, root)) = self.at("/").filter(|(_, u)| u.fs != "btrfs") {
            let fs = fs_name(&root.fs);
            v.push(t(
                &format!("Con {fs} no se guardan copias del sistema: si una actualización sale mal, no se puede volver atrás. Con Btrfs, sí."),
                &format!("With {fs} no copies of the system are kept: if an update goes wrong, there is no going back. With Btrfs, there is."),
            ));
        }
        v
    }
}

impl Slot {
    fn kind(&self) -> String {
        let row = disks::Row { path: String::new(), start: 0, size: 0, rest: self.rest.clone() };
        row.field("type").to_owned()
    }
    pub fn uuid(&self) -> String {
        let row = disks::Row { path: String::new(), start: 0, size: 0, rest: self.rest.clone() };
        row.field("uuid").to_owned()
    }
}

fn check_folder(u: &Use, size: u64) -> Res {
    let m = u.mount.as_str();
    let clean = m == "/" || (m.starts_with('/') && m[1..].split('/').all(|p| !p.is_empty() && p != "." && p != ".."));
    if !clean || m.len() > 200 || m.chars().any(|c| c.is_control() || c.is_whitespace() || "\\\"'#".contains(c)) {
        return Err(t(
            &format!("«{m}» no vale como carpeta: escríbela entera, como «/home», sin espacios"),
            &format!("“{m}” is not a valid folder: write all of it, like “/home”, without spaces"),
        ));
    }
    // What each update downloads goes there.
    if ["/var", "/var/cache", "/var/cache/pacman", "/var/cache/pacman/pkg"].contains(&m) && size < MIN_CACHE {
        return Err(t(
            &format!("{m} necesita {}: ahí se guarda lo que descarga cada actualización", gib(MIN_CACHE)),
            &format!("{m} needs {}: what each update downloads is kept there", gib(MIN_CACHE)),
        ));
    }
    let top = format!("/{}", m[1..].split('/').next().unwrap_or_default());
    let never = ["/bin", "/dev", "/etc", "/lib", "/lib64", "/proc", "/root", "/run", "/sbin", "/sys", "/tmp", "/usr"];
    if never.contains(&top.as_str()) {
        return Err(t(
            &format!("{m} tiene que estar en la partición del sistema"),
            &format!("{m} must be in the system partition"),
        ));
    }
    if (top == "/boot" && m != "/boot" && m != "/boot/efi") || (["/efi", "/boot/efi"].contains(&m) && u.fs != "fat32") {
        return Err(t(&format!("{m} no se usa así"), &format!("{m} is not used like that")));
    }
    // What another system left in them would mix with the new one.
    if !u.format && m != "/" && (top == "/var" || (m == "/boot" && u.fs != "fat32")) {
        return Err(t(
            &format!("la partición de {m} se tiene que formatear"),
            &format!("the partition of {m} must be formatted"),
        ));
    }
    if u.encrypt && m == "/boot" {
        return Err(t("la partición de arranque no se puede cifrar", "the boot partition can't be encrypted"));
    }
    // The system needs in them permissions and links that FAT does not have.
    if u.fs == "fat32" && ["/home", "/var", "/opt", "/srv"].contains(&top.as_str()) {
        return Err(t(&format!("{m} no puede ser FAT32"), &format!("{m} can't be FAT32")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{answers::tests::sample, disks::tests::windows};

    const G: u64 = 1 << 30;

    fn try_build(change: Value) -> Res<Layout> {
        Layout::build(&sample(change), &windows())
    }
    fn build(change: Value) -> Layout {
        try_build(change).unwrap()
    }
    /// Everything that is not used, shrunk or deleted has its line as it was.
    fn untouched(l: &Layout) -> usize {
        let same = |s: &&Slot| s.used.is_none() && s.shrunk().is_none();
        let script = l.script_with(512).unwrap();
        for s in l.slots.iter().filter(same) {
            let r = l.disk.layout.rows.iter().find(|r| r.path == s.path).unwrap();
            assert_eq!((s.start, s.size, &s.rest), (r.start, r.size, &r.rest));
            assert!(script.contains(&format!("{} : start={}, size={}, {}\n", r.path, r.start / 512, r.size / 512, r.rest)));
        }
        l.slots.iter().filter(same).count()
    }
    fn no_overlap(l: &Layout) {
        let mut v: Vec<_> = l.slots.iter().map(|s| (s.start, s.start + s.size)).collect();
        v.sort();
        assert!(v.windows(2).all(|w| w[0].1 <= w[1].0), "{v:?}");
        assert!(v[0].0 >= MIB && v[v.len() - 1].1 <= l.limits().1);
    }

    #[test]
    fn erase() {
        let l = build(json!({}));
        assert_eq!((l.slots.len(), l.deleted.len(), l.slots[0].path.as_str()), (2, 4, "/dev/vdb1"));
        assert_eq!((l.slots[0].start, l.slots[0].size), (MIB, G));
        assert_eq!(l.slots[1].size, 119 * G - 2 * MIB);
        no_overlap(&l);
        assert!(l.script_with(4096).unwrap().starts_with("label: gpt\nunit: sectors\n/dev/vdb1 : start=256, "));
        assert!(l.warnings(&[windows()]).iter().any(|w| w.contains("Windows")));
        assert_eq!(device("/dev/nvme0n1", 2), "/dev/nvme0n1p2");
    }

    #[test]
    fn free() {
        let l = build(json!({"mode":"free","encrypt":"ocho o más"}));
        assert_eq!((untouched(&l), l.slots[4].path.as_str(), l.slots[5].path.as_str()), (4, "/dev/vdb5", "/dev/vdb6"));
        assert!(l.at("/").unwrap().1.encrypt && !l.esp().unwrap().1.encrypt);
        no_overlap(&l);
        let mut full = windows();
        full.layout.end = full.layout.rows[3].start + full.layout.rows[3].size;
        assert!(Layout::build(&sample(json!({"mode":"free"})), &full).is_err());
        full.table = "dos".into();
        assert!(Layout::build(&sample(json!({"mode":"free"})), &full).is_err_and(|e| e.contains("GPT")));
    }

    #[test]
    fn replace() {
        let l = build(json!({"mode":"replace","part":"/dev/vdb3"}));
        assert_eq!((untouched(&l), l.deleted.len()), (3, 1));
        // The names of the new ones are not those of the deleted one.
        assert_eq!(l.slots[3].path, "/dev/vdb5");
        assert!(l.slots[3].start >= 444416 * 512 && l.slots[4].start + l.slots[4].size <= 147245056 * 512);
        no_overlap(&l);
        for bad in ["/dev/vdb4", "/dev/vdb9", ""] {
            assert!(try_build(json!({"mode":"replace","part":bad})).is_err(), "{bad}");
        }
    }

    #[test]
    fn shrink() {
        let l = build(json!({"mode":"shrink","part":"/dev/vdb3","part_size":40 * G}));
        let s = &l.slots[2];
        assert_eq!((untouched(&l), s.size, s.shrunk(), s.start), (3, 40 * G, Some(70 * G), 444416 * 512));
        assert_eq!(l.slots[4].start, s.start + s.size);
        assert!(l.slots[5].start + l.slots[5].size <= 147245056 * 512);
        no_overlap(&l);
        for bad in [0, 24 * G, 60 * G, 70 * G, 71 * G, u64::MAX] {
            assert!(try_build(json!({"mode":"shrink","part":"/dev/vdb3","part_size":bad})).is_err(), "{bad}");
        }
        assert!(try_build(json!({"mode":"shrink","part":"/dev/vdb1","part_size":MIB})).is_err());
    }

    fn manual(ops: Value, loader: &str) -> Res<Layout> {
        try_build(json!({"mode":"manual","manual":ops,"bootloader":loader}))
    }

    #[test]
    fn by_hand() {
        let free = (147245056 + 1433600) * 512u64;
        let create = |at: u64, size: u64, fs: &str, mount: &str| json!({"op":"create","start":free + at,"size":size,"fs":fs,"mount":mount,"label":"","encrypt":false});
        let l = manual(
            json!([create(0, G, "fat32", "/boot"), create(G, 25 * G, "ext4", "/"), create(26 * G, 10 * G, "xfs", "/home")]),
            "limine",
        )
        .unwrap();
        assert_eq!((untouched(&l), l.slots.len()), (4, 7));
        no_overlap(&l);
        let orders: Vec<Value> = l.after().into_iter().filter(|p| p["new"] == true).map(|p| p["order"].clone()).collect();
        assert_eq!(orders, [1, 2, 3]);
        let mut open =
            json!([create(0, G, "fat32", "/boot"), create(G, 25 * G, "ext4", "/"), create(26 * G, 10 * G, "xfs", "/home")]);
        open[1]["encrypt"] = json!(true);
        let ops = json!({"mode":"manual","manual":open,"bootloader":"limine","encrypt":"ocho o más"});
        assert!(build(ops).warnings(&[]).iter().any(|w| w == "Solo se cifra el sistema. Queda sin cifrar: /home."));
        let both = json!([{"op":"table"}, {"op":"create","start":0,"size":G,"fs":"fat32","mount":"/boot"}, {"op":"create","start":G,"size":100 * G,"fs":"f2fs","mount":"/"}]);
        let l = manual(both, "systemd-boot").unwrap();
        assert!(l.fresh && l.slots.len() == 2);
        no_overlap(&l);
        let l = manual(
            json!([{"op":"delete","part":"/dev/vdb4"}, {"op":"use","part":"/dev/vdb1","format":false,"mount":"/efi"},
            {"op":"use","part":"/dev/vdb3","format":true,"fs":"btrfs","mount":"/","label":"Mi disco"}]),
            "grub",
        )
        .unwrap();
        assert_eq!((untouched(&l), l.deleted.len(), l.esp().unwrap().0.path.as_str()), (1, 1, "/dev/vdb1"));
        assert!(l.slots[0].rest.contains("EFI system partition"));
        // Formatted for Linux, it no longer says that it is of Windows.
        assert!(l.slots[2].rest.starts_with(&format!("type={ROOT_TYPE}, uuid=544583F7")));

        let boot = || create(0, G, "fat32", "/boot");
        let root = || create(G, 25 * G, "btrfs", "/");
        for (bad, loader) in [
            (json!([]), "limine"),
            (json!([root()]), "limine"),
            (json!([boot()]), "limine"),
            (json!([boot(), create(G, 5 * G, "btrfs", "/")]), "limine"),
            (json!([boot(), create(G, 25 * G, "fat32", "/")]), "limine"),
            (json!([boot(), create(G, 25 * G, "ntfs", "/")]), "limine"),
            (json!([boot(), root(), root()]), "limine"),
            (json!([boot(), root(), create(30 * G, G, "ext4", "/var")]), "limine"),
            (json!([boot(), root(), create(30 * G, 25 * G, "btrfs", "/home")]), "limine"),
            (json!([boot(), root(), create(30 * G, G, "btrfs", "/usr/local")]), "limine"),
            (json!([boot(), root(), create(30 * G, G, "btrfs", "/a/../etc")]), "limine"),
            (json!([boot(), root(), create(30 * G, G, "btrfs", "/a b")]), "limine"),
            (json!([boot(), root(), create(30 * G, G, "btrfs", "/")]), "limine"),
            (json!([boot(), root(), {"op":"table"}]), "limine"),
            (json!([boot(), root(), {"op":"use","part":"/dev/vdb9","format":false,"mount":"/home"}]), "limine"),
            (
                json!([boot(), root(), {"op":"use","part":"/dev/vdb3","format":false,"mount":"/mnt/w"}, {"op":"delete","part":"/dev/vdb3"}]),
                "limine",
            ),
            // The one of Windows, too small for the kernel.
            (json!([root(), {"op":"use","part":"/dev/vdb1","format":false,"mount":"/boot"}]), "limine"),
            (json!([root(), create(0, G, "fat32", "/efi")]), "limine"),
            (json!([create(G, 25 * G, "xfs", "/"), create(0, G, "fat32", "/efi")]), "grub"),
            (json!([boot(), {"op":"create","start":free + G,"size":25 * G,"fs":"btrfs","mount":"/","encrypt":true}]), "limine"),
            (json!([boot(), {"op":"create","start":u64::MAX,"size":25 * G,"fs":"btrfs","mount":"/"}]), "limine"),
        ] {
            assert!(manual(bad.clone(), loader).is_err(), "{bad}");
        }
    }

    #[test]
    fn other_systems() {
        // The boot of this Windows is in the disk that is erased, and the rest in another.
        let (mut disk, mut other) = (windows(), windows());
        disk.parts[0].found.windows_boot = true;
        disk.parts[0].found.boots = true;
        disk.parts[2].found = Default::default();
        for (i, p) in other.parts.iter_mut().enumerate() {
            p.path = format!("/dev/sdz{i}");
        }
        let warned = |other: &Disk, text: &str| {
            let l = Layout::build(&sample(json!({})), &disk).unwrap();
            l.warnings(&[disk.clone(), other.clone()]).iter().any(|w| w.contains(text))
        };
        assert!(warned(&other, "Windows no podrá arrancar"));
        other.parts[2].found.os = "Fedora".into();
        assert!(!warned(&other, "Windows no podrá") && warned(&other, "/dev/sdz2 (Fedora)"));
        // With BitLocker: its key is needed if anything in the start changes, and it can't be shrunk.
        assert!(!warned(&other, "BitLocker"));
        other.parts[2].fs = "BitLocker".into();
        assert!(warned(&other, "guarda antes su clave de recuperación"));
        let mut d = windows();
        d.parts[2].fs = "BitLocker".into();
        d.parts[2].found = crate::probe::look("/dev/vdb3", "BitLocker", d.parts[2].size);
        assert!(Layout::build(&sample(json!({"mode":"shrink","part":"/dev/vdb3","part_size":40 * G})), &d).is_err());
        // The boot partition of the system that is replaced goes with it, unless it is of another one.
        let replaced = |starts: &str| {
            let mut d = windows();
            let free = (147245056 + 1433600) * 512u64;
            (d.layout.rows[0].start, d.layout.rows[0].size) = (free, G);
            (d.parts[0].start, d.parts[0].size) = (free, G);
            (d.parts[2].uuid, d.parts[2].fs) = ("AB-1".into(), "ext4".into());
            (d.parts[0].found.starts, d.parts[0].found.boots) = (Some(starts.into()), true);
            let l = Layout::build(&sample(json!({"mode":"replace","part":"/dev/vdb3"})), &d).unwrap();
            (l.esp().unwrap().0.path.clone(), l.slots.len(), l.warnings(&[d]).iter().any(|w| w.contains("depender")))
        };
        assert_eq!(replaced("ab-1"), ("/dev/vdb1".into(), 4, false));
        assert_eq!(replaced("cd-2").1, 5);
        // The one that a cut installation left before its root, even without a file system, and only that one.
        let cut = |change: &dyn Fn(&mut Part), name: &str| {
            let mut d = windows();
            let start = d.layout.rows[2].start + 2 * G;
            (d.layout.rows[2].start, d.parts[2].start) = (start, start);
            d.layout.rows[2].size -= 2 * G;
            d.parts[2].size -= 2 * G;
            let root = d.layout.rows[2].start;
            d.layout.rows.remove(1);
            d.parts.remove(1);
            (d.layout.rows[0].start, d.layout.rows[0].size) = (root - G, G);
            (d.parts[0].start, d.parts[0].size) = (root - G, G);
            d.layout.rows[0].rest = format!("type={ESP_TYPE}, uuid=57D791C0, name=\"{name}\"");
            change(&mut d.parts[0]);
            let l = Layout::build(&sample(json!({"mode":"replace","part":"/dev/vdb3"})), &d).unwrap();
            l.esp().unwrap().0.path.clone()
        };
        assert_eq!(cut(&|p| p.found.unfinished = true, EFI_NAME), "/dev/vdb1");
        assert_eq!(cut(&|p| p.fs.clear(), EFI_NAME), "/dev/vdb1");
        assert_eq!(cut(&|p| p.found.starts = Some("gone-1".into()), EFI_NAME), "/dev/vdb1");
        assert_ne!(cut(&|p| p.found.unfinished = true, "EFI system partition"), "/dev/vdb1");
        assert_ne!(cut(&|_| {}, EFI_NAME), "/dev/vdb1");
        // A partition of which another system starts.
        let shared = |taken: &[&'static str], loader: &str| {
            let mut d = windows();
            (d.layout.rows[0].size, d.parts[0].size) = (G, G);
            (d.parts[0].found.room, d.parts[0].found.taken) = (G, taken.to_vec());
            let ops = json!([{"op":"use","part":"/dev/vdb1","format":false,"mount":"/boot"}, {"op":"create","start":(147245056 + 1433600) * 512u64,"size":25 * G,"fs":"btrfs","mount":"/"}]);
            Layout::build(&sample(json!({"mode":"manual","manual":ops,"bootloader":loader})), &d).is_ok()
        };
        assert!(shared(&[], "limine") && shared(&["loader/loader.conf", "grub"], "limine"));
        assert!(!shared(&["vmlinuz-linux"], "limine") && !shared(&["loader/loader.conf"], "systemd-boot"));
        assert!(!shared(&["EFI/liminal"], "grub") && !shared(&["grub"], "grub"));
        let mut d = windows();
        d.layout.rows[2].rest = format!("type={}, uuid=x", disks::WINDOWS_VOLUMES[1]);
        assert!(Layout::build(&sample(json!({"mode":"free"})), &d).is_err() && Layout::build(&sample(json!({})), &d).is_ok());
    }

    #[test]
    fn shown() {
        let l = build(json!({"mode":"shrink","part":"/dev/vdb3","part_size":40 * G}));
        let after = l.after();
        assert_eq!(after.len(), 7);
        assert_eq!(
            (after[2]["os"].as_str(), after[2]["new"].as_bool(), after[2]["mount"].as_str()),
            (Some("Windows"), Some(false), Some(""))
        );
        assert_eq!(
            (after[4]["mount"].as_str(), after[4]["new"].as_bool(), after[4]["fs"].as_str()),
            (Some("/"), Some(true), Some("btrfs"))
        );
        assert_eq!(l.steps().len(), 3);
        assert!(!l.warnings(&[windows()]).iter().any(|w| w.contains("Btrfs")));
        let l = build(json!({"mode":"shrink","part":"/dev/vdb3","part_size":40 * G,"fs":"ext4"}));
        assert!(l.warnings(&[windows()]).iter().any(|w| w.contains("ext4") && w.contains("Btrfs")));
        let l = build(json!({"mode":"shrink","part":"/dev/vdb3","part_size":40 * G}));
        assert_eq!(l.warnings(&[windows()]).len(), 2);
    }
}
