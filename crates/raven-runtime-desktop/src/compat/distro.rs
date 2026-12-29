use std::{
    fmt::Write as _,
    fs,
    io::{self, Read},
    path::{Component, Path},
};

pub const MAX_SIZE: u64 = 1 << 30;

pub fn allowed_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let Some((host, path)) = rest.split_once('/') else {
        return false;
    };
    host.ends_with(".dl2.discordapp.net")
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
        && path.starts_with("distro/phoenix/")
}

pub fn unpack(package: impl Read, to: &Path) -> io::Result<()> {
    let mut archive = tar::Archive::new(brotli_decompressor::Decompressor::new(package, 1 << 16));
    for entry in archive.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path()?.into_owned();
        let Ok(rel) = path.strip_prefix("files") else {
            continue;
        };
        if rel.as_os_str().is_empty()
            || !rel
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            continue;
        }
        let dest = to.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        entry.unpack(&dest)?;
    }
    Ok(())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_discords_package_host() {
        assert!(allowed_url(
            "https://canary.dl2.discordapp.net/distro/phoenix/canary/win/x64/2.0.100809/full.distro"
        ));
        assert!(!allowed_url(
            "http://canary.dl2.discordapp.net/distro/phoenix/canary/win/x64/2.0.100809/full.distro"
        ));
        assert!(!allowed_url(
            "https://example.com/distro/phoenix/canary/win/x64/2.0.100809/full.distro"
        ));
        assert!(!allowed_url("https://canary.dl2.discordapp.net/other/file"));
        for host in [
            "evil.example?",
            "evil.example#",
            "evil.example/x?",
            "user@evil.example?",
            "evil.example\\",
        ] {
            assert!(
                !allowed_url(&format!(
                    "https://{host}.dl2.discordapp.net/distro/phoenix/canary/win/x64/2.0.100809/full.distro"
                )),
                "{host}",
            );
        }
    }

    #[test]
    fn writes_hashes_as_hex() {
        assert_eq!(hex(&[0x00, 0xAB, 0x7F]), "00ab7f");
    }
}
