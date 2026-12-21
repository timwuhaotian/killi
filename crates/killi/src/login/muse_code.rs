use anyhow::{Result, bail};

use crate::config::{Config, killi_home, muse_ours};

pub(super) fn signed_in() -> bool {
    Config::load().is_ok_and(|config| config.find_provider(muse_ours).is_some_and(|(_, key)| key))
}

pub(super) fn login() -> Result<()> {
    eprintln!("{}", crate::config::MUSE_ABOUT);
    let key = crate::config::read_secret("Paste your Muse Code API key: ")?;
    let key = key.trim();
    if key.is_empty() {
        bail!("no key given, so nothing changed");
    }
    println!("{}", crate::config::add_muse(key)?.report());
    Ok(())
}

pub(super) fn logout() -> Result<()> {
    let path = killi_home().join("config.toml");
    let name = Config::load().ok().and_then(|config| {
        config
            .find_provider(muse_ours)
            .map(|(name, _)| name.to_string())
    });
    match name {
        Some(name) if crate::config::remove_provider_key(&path, &name)? => {
            println!("Took the Muse Code key out of {}.", path.display());
        }
        _ => println!("killi has no Muse Code key."),
    }
    Ok(())
}
