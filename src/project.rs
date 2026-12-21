use selvedge::Project;

pub const REMUDA: Project = Project {
    binaries: &["remuda"],
    repo: "Arzaroth/remuda",
    repo_env: "REMUDA_REPO",
    version: env!("CARGO_PKG_VERSION"),
    frontends: &[],
    aliases: &[],
    legacy: &[],
    msi_marker_key: None,
    targets: selvedge::SHORT_TARGETS,
};

/// selvedge downloads what the release workflow publishes, and nothing checks
/// the two agree until an update 404s on a user's machine.
#[cfg(test)]
mod tests {
    use super::*;
    use selvedge::update::{ARCHIVE_SUFFIX, arch_target};

    fn release_workflow() -> String {
        std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/.github/workflows/release.yml"
        ))
        .expect("release.yml")
    }

    #[test]
    fn the_release_publishes_the_archive_this_binary_downloads() {
        let release = release_workflow();
        assert!(
            release.contains(
                "for target in linux-x86_64 linux-aarch64 macos-x86_64 macos-aarch64; do"
            )
        );
        assert!(release.contains("\"dist/remuda-$safe-$target.tar.gz\""));
        let wanted = format!(
            "{}{ARCHIVE_SUFFIX}",
            arch_target(&REMUDA).expect("a known arch")
        );
        assert!(
            [
                "linux-x86_64.tar.gz",
                "linux-aarch64.tar.gz",
                "macos-x86_64.tar.gz",
                "macos-aarch64.tar.gz"
            ]
            .contains(&wanted.as_str()),
            "apply() asks for {wanted}"
        );
        assert!(
            release.contains("dist/*.tar.gz"),
            "the archives are never uploaded"
        );
    }

    #[test]
    fn the_archive_carries_the_binary_at_its_root() {
        assert!(release_workflow().contains(&format!("\"$stage/{}\"", REMUDA.primary())));
    }

    #[test]
    fn the_installer_downloads_the_archive_the_release_publishes() {
        let install =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/install.sh"))
                .expect("install.sh");
        assert!(install.contains("remuda-$tag-$os-$arch.tar.gz"));
        assert!(install.contains(REMUDA.repo));
    }

    #[test]
    fn every_unit_ships_in_the_archive_and_the_installer_installs_it() {
        assert!(release_workflow().contains(r#"cp systemd/* "$stage/systemd/""#));
        let install =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/install.sh"))
                .expect("install.sh");
        let units = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/systemd")).unwrap();
        for unit in units {
            let name = unit.unwrap().file_name();
            let name = name.to_str().unwrap();
            assert!(
                install.contains(&format!("\"$tmp/systemd/{name}\"")),
                "install.sh never installs {name}"
            );
        }
    }

    #[test]
    fn the_retired_publisher_refuses_before_running_tools() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("release.sh");
        std::fs::write(&script, include_str!("../scripts/release.sh")).unwrap();
        let output = std::process::Command::new("/bin/bash")
            .current_dir(dir.path())
            .env_clear()
            .env("PATH", dir.path())
            .arg(script)
            .arg("1.2.3")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let message = String::from_utf8(output.stderr).unwrap();
        assert_eq!(message.lines().count(), 1);
        assert!(message.contains(".claude/skills/release/SKILL.md"));
    }

    #[test]
    fn the_release_refuses_a_tag_the_binary_disagrees_with() {
        assert!(release_workflow().contains("does not match the binary's version"));
    }
}
