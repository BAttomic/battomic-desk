//! Leitura dos hosts declarados no `~/.ssh/config`.

use std::path::PathBuf;

pub fn config_path() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join(".ssh").join("config"))
}

/// Aliases das linhas `Host`, na ordem do arquivo, sem curingas (`*`, `?`, `!`).
pub fn hosts() -> Vec<String> {
    config_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| parse_hosts(&text))
        .unwrap_or_default()
}

pub fn parse_hosts(text: &str) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((key, rest)) = line.split_once(|c: char| c.is_whitespace() || c == '=') else {
            continue;
        };
        if !key.eq_ignore_ascii_case("host") {
            continue;
        }
        let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '=');
        for alias in rest.split_whitespace() {
            let alias = alias.trim_matches('"');
            if alias.is_empty() || alias.contains(['*', '?', '!']) {
                continue;
            }
            if !hosts.iter().any(|h| h == alias) {
                hosts.push(alias.to_owned());
            }
        }
    }
    hosts
}

#[cfg(test)]
mod tests {
    use super::parse_hosts;

    #[test]
    fn le_hosts_e_ignora_curingas() {
        let text = "\
# comentário
Host prod-app
    HostName 10.0.0.1
host staging extra
Host *
Host = igual
Match host foo
  User x
Host prod-app
";
        assert_eq!(parse_hosts(text), ["prod-app", "staging", "extra", "igual"]);
    }
}
