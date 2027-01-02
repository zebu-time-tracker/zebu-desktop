//! Who updates this copy.
//!
//! The .deb and .rpm add the Zebu package repository (src-tauri/packaging), so
//! the system's own updates bring new versions. The app then has nothing to
//! offer itself: it only says so, and asks for a restart once the system has
//! replaced the files it is running from. Where the repository is switched off
//! or missing, and for the AppImage, the app updates itself as it does elsewhere.

use tauri::utils::config::BundleType;
use tauri::utils::platform::bundle_type;

const APT: &str = "/etc/apt/sources.list.d/zebu.sources";
const DNF: &str = "/etc/yum.repos.d/zebu.repo";

/// "app" (it updates itself), "system", or "restart" (a newer package has replaced it).
pub fn state() -> &'static str {
    let package = matches!(bundle_type(), Some(BundleType::Deb | BundleType::Rpm));
    let managed = match bundle_type() {
        Some(BundleType::Deb) => std::fs::read_to_string(APT).is_ok_and(|repo| apt_enabled(&repo)),
        Some(BundleType::Rpm) => std::fs::read_to_string(DNF).is_ok_and(|repo| dnf_enabled(&repo)),
        _ => false,
    };
    // Linux marks the running program's file once another has taken its place
    let replaced = || std::fs::read_link("/proc/self/exe").is_ok_and(|exe| exe.to_string_lossy().ends_with(" (deleted)"));
    // also with the repository off: the package can be installed by hand
    match managed {
        _ if package && replaced() => "restart",
        true => "system",
        false => "app",
    }
}

fn setting<'a>(file: &'a str, name: &str, separator: char) -> Option<&'a str> {
    file.lines().filter(|line| !line.trim_start().starts_with('#')).find_map(|line| {
        let (key, value) = line.split_once(separator)?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn apt_enabled(repo: &str) -> bool {
    !repo.trim().is_empty() && !setting(repo, "Enabled", ':').is_some_and(|v| ["no", "false", "0"].contains(&v.to_lowercase().as_str()))
}

fn dnf_enabled(repo: &str) -> bool {
    repo.contains("[zebu]") && !setting(repo, "enabled", '=').is_some_and(|v| ["0", "no", "false"].contains(&v.to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEB: &str = include_str!("../../packaging/deb-postinst.sh");
    const RPM: &str = include_str!("../../packaging/rpm-post.sh");

    fn heredoc(script: &str) -> &str {
        script.split("<<'EOF'\n").nth(1).unwrap().split("EOF\n").next().unwrap()
    }

    #[test]
    fn the_repositories_the_packages_add_are_on_until_switched_off() {
        assert!(apt_enabled(heredoc(DEB)));
        assert!(!apt_enabled(&format!("Enabled: no\n{}", heredoc(DEB))));
        assert!(!apt_enabled(""));
        assert!(dnf_enabled(heredoc(RPM)));
        assert!(!dnf_enabled(&heredoc(RPM).replace("enabled=1", "enabled=0")));
        assert!(!dnf_enabled(""));
    }

    #[test]
    fn a_build_that_came_from_no_package_updates_itself() {
        assert_eq!(state(), "app");
    }
}
