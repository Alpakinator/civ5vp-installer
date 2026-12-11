//! Puts the LuaJIT engine the release workflow built inside the launcher, with LuaJIT's
//! licence (`src/luajit/released.rs`). `CIV5VP_LUAJIT_ENGINE` names the folder the workflow's
//! `build-luajit` example wrote them to; without it - a developer's own build - both are left
//! empty, and the launcher builds the engine itself as before.

use std::path::PathBuf;

const ENGINE: &str = "lua51_Win32.dll";
const NOTICE: &str = "LuaJIT-COPYRIGHT.txt";

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-env-changed=CIV5VP_LUAJIT_ENGINE");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").ok_or("cargo sets no OUT_DIR")?);
    let (engine, notice) = match std::env::var_os("CIV5VP_LUAJIT_ENGINE") {
        Some(folder) => {
            let folder = PathBuf::from(folder);
            let read = |name: &str| {
                let path = folder.join(name);
                println!("cargo:rerun-if-changed={}", path.display());
                std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))
            };
            let (engine, notice) = (read(ENGINE)?, read(NOTICE)?);
            // A release must not go out with half of it.
            if engine.is_empty() || notice.is_empty() {
                return Err(format!("{} holds an empty {ENGINE} or {NOTICE}", folder.display()));
            }
            (engine, notice)
        }
        None => (Vec::new(), Vec::new()),
    };
    for (name, bytes) in [(ENGINE, engine), (NOTICE, notice)] {
        let path = out.join(name);
        std::fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}
