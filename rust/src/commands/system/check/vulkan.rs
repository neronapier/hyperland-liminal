//! Whether each graphics card really answers through Vulkan, which is what games use. `vulkaninfo` is not in the system, and
//! it only says what there is: here each card is also given an (empty) piece of work and has to say that it has done it.
//!
//! A faulty driver ends the program that uses it, so this runs apart: `gather` starts `liminal system check vulkan`, which
//! writes a line before touching each card and another one after.
use crate::util::*;
use serde_json::{Value, json};
use std::{
    ffi::{CStr, c_char, c_void},
    io::Write,
    process::{Command, Stdio},
    ptr::{null, null_mut},
    time::Duration,
};

/// A card that was asleep takes a few seconds.
const LIMIT: Duration = Duration::from_secs(25);

/// What each card has answered: `{vendor, device, name, type, ok, error}`. `ok` is null in the one where the driver crashed.
pub fn gather() -> Value {
    let Ok(me) = std::env::current_exe() else { return json!([]) };
    let mut c = Command::new(me);
    c.args(["system", "check", "vulkan"]).stdin(Stdio::null()).stderr(Stdio::null());
    // Its output goes to a file in memory: what it wrote before getting stuck also counts.
    let Ok(out) = input(b"") else { return json!([]) };
    let Ok(copy) = out.try_clone() else { return json!([]) };
    let _ = run_for(LIMIT, c.stdout(copy));
    use std::io::{Read, Seek};
    let (mut out, mut text) = (out, String::new());
    let _ = out.rewind().and_then(|()| out.read_to_string(&mut text));
    json!(read(&text))
}

/// The lines of the program: the second one of each card completes the first.
fn read(text: &str) -> Vec<Value> {
    let mut all: Vec<Value> = vec![];
    for v in text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        match all.iter_mut().find(|a| a["n"] == v["n"]) {
            Some(a) => *a = v,
            None => all.push(v),
        }
    }
    all
}

pub fn probe() -> Res<i32> {
    let vk = Library::open()?;
    // SAFETY: the structures are the ones of the specification of Vulkan 1.0 and live longer than each call.
    unsafe { ask(&vk) }
}

struct Library(*mut c_void);

impl Library {
    fn open() -> Res<Self> {
        // SAFETY: the name is a constant; the library is never closed.
        let handle = unsafe { libc::dlopen(c"libvulkan.so.1".as_ptr(), libc::RTLD_NOW) };
        if handle.is_null() { Err("falta libvulkan".into()) } else { Ok(Self(handle)) }
    }

    /// SAFETY: `T` has to be the type of that function.
    unsafe fn get<T: Copy>(&self, name: &CStr) -> Res<T> {
        const { assert!(size_of::<T>() == size_of::<*mut c_void>()) };
        let f = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        if f.is_null() {
            return Err(format!("falta {}", name.to_string_lossy()));
        }
        Ok(unsafe { std::mem::transmute_copy(&f) })
    }
}

type Handle = *mut c_void;

#[repr(C)]
struct AppInfo {
    kind: u32,
    next: *const c_void,
    name: *const c_char,
    version: u32,
    engine: *const c_char,
    engine_version: u32,
    api: u32,
}
#[repr(C)]
struct InstanceInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    app: *const AppInfo,
    layers: u32,
    layer_names: *const c_void,
    extensions: u32,
    extension_names: *const c_void,
}
#[repr(C)]
struct QueueInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    family: u32,
    count: u32,
    priorities: *const f32,
}
#[repr(C)]
struct DeviceInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    queues: u32,
    queue_infos: *const QueueInfo,
    layers: u32,
    layer_names: *const c_void,
    extensions: u32,
    extension_names: *const c_void,
    features: *const c_void,
}
#[repr(C)]
struct FenceInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
}
/// The first fields; the rest, some 800 bytes of limits, is only room.
#[repr(C, align(8))]
struct Properties {
    api: u32,
    driver: u32,
    vendor: u32,
    device: u32,
    kind: u32,
    name: [c_char; 256],
    rest: [u8; 2048],
}

const TIMEOUT_NS: u64 = 5_000_000_000;

fn say(v: &Value) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{v}").and_then(|()| out.flush());
}

unsafe fn ask(vk: &Library) -> Res<i32> {
    unsafe {
        let create: unsafe extern "C" fn(*const InstanceInfo, *const c_void, *mut Handle) -> i32 = vk.get(c"vkCreateInstance")?;
        let list: unsafe extern "C" fn(Handle, *mut u32, *mut Handle) -> i32 = vk.get(c"vkEnumeratePhysicalDevices")?;
        let properties: unsafe extern "C" fn(Handle, *mut Properties) = vk.get(c"vkGetPhysicalDeviceProperties")?;
        let app = AppInfo {
            kind: 0,
            next: null(),
            name: c"liminal".as_ptr(),
            version: 1,
            engine: null(),
            engine_version: 0,
            api: 1 << 22,
        };
        let info = InstanceInfo {
            kind: 1,
            next: null(),
            flags: 0,
            app: &app,
            layers: 0,
            layer_names: null(),
            extensions: 0,
            extension_names: null(),
        };
        let mut instance = null_mut();
        // Without any driver of Vulkan this already fails, and it is an answer: no card.
        if create(&info, null(), &mut instance) != 0 {
            return Ok(0);
        }
        let mut cards = [null_mut(); 16];
        let mut n = cards.len() as u32;
        // 5: there are more than fit.
        if ![0, 5].contains(&list(instance, &mut n, cards.as_mut_ptr())) {
            return Ok(0);
        }
        for (i, card) in cards[..n as usize].iter().enumerate() {
            let mut p: Properties = std::mem::zeroed();
            properties(*card, &mut p);
            p.name[255] = 0;
            let mut row = json!({
                "n": i, "vendor": p.vendor, "device": p.device, "ok": null,
                "name": CStr::from_ptr(p.name.as_ptr()).to_string_lossy(),
                "type": match p.kind { 1 => "integrated", 2 => "discrete", 3 => "virtual", 4 => "processor", _ => "other" },
            });
            say(&row);
            let done = work(vk, *card);
            row["ok"] = done.is_ok().into();
            row["error"] = done.err().into();
            say(&row);
        }
        // Without undoing anything: the end of the program does it, and closing is where some drivers get stuck.
        Ok(0)
    }
}

unsafe fn work(vk: &Library, card: Handle) -> Res {
    unsafe {
        let families: unsafe extern "C" fn(Handle, *mut u32, *mut [u32; 6]) =
            vk.get(c"vkGetPhysicalDeviceQueueFamilyProperties")?;
        let create: unsafe extern "C" fn(Handle, *const DeviceInfo, *const c_void, *mut Handle) -> i32 =
            vk.get(c"vkCreateDevice")?;
        let queue_of: unsafe extern "C" fn(Handle, u32, u32, *mut Handle) = vk.get(c"vkGetDeviceQueue")?;
        let fence_of: unsafe extern "C" fn(Handle, *const FenceInfo, *const c_void, *mut u64) -> i32 =
            vk.get(c"vkCreateFence")?;
        let submit: unsafe extern "C" fn(Handle, u32, *const c_void, u64) -> i32 = vk.get(c"vkQueueSubmit")?;
        let wait: unsafe extern "C" fn(Handle, u32, *const u64, u32, u64) -> i32 = vk.get(c"vkWaitForFences")?;
        let failed = |what: &str, code: i32| if code == 0 { Ok(()) } else { Err(format!("{what}: {code}")) };

        let mut all = [[0u32; 6]; 16];
        let mut n = all.len() as u32;
        families(card, &mut n, all.as_mut_ptr());
        // 1: it draws.
        let family = all[..n as usize].iter().position(|f| f[0] & 1 == 1).ok_or("no dibuja")? as u32;
        let priority = 1f32;
        let queue_info = QueueInfo { kind: 2, next: null(), flags: 0, family, count: 1, priorities: &priority };
        let info = DeviceInfo {
            kind: 3,
            next: null(),
            flags: 0,
            queues: 1,
            queue_infos: &queue_info,
            layers: 0,
            layer_names: null(),
            extensions: 0,
            extension_names: null(),
            features: null(),
        };
        let (mut device, mut queue, mut fence) = (null_mut(), null_mut(), 0u64);
        failed("vkCreateDevice", create(card, &info, null(), &mut device))?;
        queue_of(device, family, 0, &mut queue);
        failed("vkCreateFence", fence_of(device, &FenceInfo { kind: 8, next: null(), flags: 0 }, null(), &mut fence))?;
        failed("vkQueueSubmit", submit(queue, 0, null(), fence))?;
        failed("vkWaitForFences", wait(device, 1, &fence, 1, TIMEOUT_NS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_is_told_apart() {
        let two = "{\"n\":0,\"ok\":null}\n{\"n\":0,\"ok\":true}\n{\"n\":1,\"ok\":null}\n{\"n\":1,";
        assert_eq!(read(two), [json!({"n": 0, "ok": true}), json!({"n": 1, "ok": null})]);
        assert!(read("").is_empty());
    }

    #[test]
    fn sizes_of_the_specification() {
        assert_eq!((size_of::<AppInfo>(), size_of::<InstanceInfo>()), (48, 64));
        assert_eq!((size_of::<QueueInfo>(), size_of::<DeviceInfo>(), size_of::<FenceInfo>()), (40, 72, 24));
        assert_eq!(std::mem::offset_of!(Properties, name), 20);
    }
}
