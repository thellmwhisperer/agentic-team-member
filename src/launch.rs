//! The environment of the `atm run` that launched a run. It can hold secrets:
//! it travels in the request, stays in memory and is never written to disk.
use super::*;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    os::unix::ffi::{OsStrExt, OsStringExt},
};

pub type Environment = BTreeMap<OsString, OsString>;
thread_local! {
    // Set on the thread of a run. Any other thread uses its process's own.
    static LAUNCH: RefCell<Option<Environment>> = const { RefCell::new(None) };
}

// A value need not be UTF-8: each byte travels as the character of its number.
fn text(v: &OsStr) -> String {
    v.as_bytes().iter().map(|&b| char::from(b)).collect()
}
/// This process's environment, as the `KEY=VALUE` list of a run request.
pub fn request() -> V {
    env::vars_os()
        .collect::<Environment>()
        .iter()
        .map(|(k, v)| format!("{}={}", text(k), text(v)))
        .collect()
}
/// The environment a run request carries. An error never shows a value.
pub fn parse(list: &V) -> Res<Environment> {
    let entry = |v: &V| {
        let bytes = v.as_str()?.chars().map(|c| u8::try_from(c).ok());
        let mut key = bytes.collect::<Option<Vec<_>>>()?;
        // A name can start with `=`, as the standard library reads it.
        let value = key.split_off(1 + key.iter().skip(1).position(|&b| b == b'=')?);
        (!value.contains(&0) && !key.contains(&0)).then(|| {
            (
                OsString::from_vec(key),
                OsString::from_vec(value[1..].into()),
            )
        })
    };
    let mut out = Environment::new();
    for v in list.as_array().ok_or("launch_env is not a list")? {
        let (key, value) = entry(v).ok_or("launch_env has an entry that is not KEY=VALUE")?;
        if out.contains_key(&key) {
            return Err(format!("launch_env repeats {}", key.display()));
        }
        out.insert(key, value);
    }
    Ok(out)
}
/// Gives the commands this thread starts from now on the launch's environment.
pub fn enter(launch: Option<Environment>) {
    LAUNCH.set(launch)
}
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    LAUNCH.with_borrow(|launch| {
        if let Some(vars) = launch {
            cmd.env_clear().envs(vars);
        }
    });
    cmd
}
pub fn variable(key: &str) -> Option<String> {
    LAUNCH.with_borrow(|launch| match launch {
        Some(vars) => vars.get(OsStr::new(key))?.to_str().map(str::to_owned),
        None => env::var(key).ok(),
    })
}
