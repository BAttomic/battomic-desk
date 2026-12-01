//! Skills locais do Claude (`~/.claude/skills`) e o pacote enviado por sessão.
//!
//! As skills marcadas viram um plugin temporário, carregado com `claude --plugin-dir`:
//! ```text
//! .claude-plugin/plugin.json
//! skills/<skill>/SKILL.md (+ arquivos da skill)
//! ```

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct LocalSkill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
}

pub fn skills_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join(".claude").join("skills"))
}

/// Lista as skills locais (pastas com `SKILL.md`), em ordem alfabética.
pub fn local_skills() -> Vec<LocalSkill> {
    let Some(dir) = skills_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut skills: Vec<LocalSkill> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let skill_md = std::fs::read_to_string(path.join("SKILL.md")).ok()?;
            Some(LocalSkill {
                name: entry.file_name().to_string_lossy().into_owned(),
                description: description(&skill_md),
                path,
            })
        })
        .collect();
    skills.sort_by_key(|s| s.name.to_lowercase());
    skills
}

/// Campo `description` do cabeçalho YAML do `SKILL.md`.
fn description(skill_md: &str) -> String {
    let mut lines = skill_md.lines();
    if lines.next().map(str::trim) != Some("---") {
        return String::new();
    }
    for line in lines {
        let line = line.trim();
        if line == "---" {
            break;
        }
        if let Some(rest) = line.strip_prefix("description:") {
            let text = rest.trim().trim_matches(|c| c == '"' || c == '\'');
            return text.chars().take(300).collect();
        }
    }
    String::new()
}

const MAX_BUNDLE: u64 = 32 * 1024 * 1024;
const SKIP_DIRS: [&str; 4] = [".git", "node_modules", "__pycache__", ".venv"];

/// Monta o tar do plugin com as skills escolhidas e as skills do próprio app
/// (`builtin`: nome e conteúdo do SKILL.md).
pub fn bundle(skills: &[LocalSkill], builtin: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let mut builder = tar::Builder::new(Vec::new());
    let manifest = format!(
        "{{\n  \"name\": \"battomic-desk\",\n  \"version\": \"{}\",\n  \"description\": \"Skills escolhidas no B_Attomic Desk para esta sessão\"\n}}\n",
        env!("CARGO_PKG_VERSION")
    );
    append_bytes(
        &mut builder,
        ".claude-plugin/plugin.json",
        manifest.as_bytes(),
        0o644,
    )?;
    for (name, skill_md) in builtin {
        append_bytes(
            &mut builder,
            &format!("skills/{name}/SKILL.md"),
            skill_md.as_bytes(),
            0o644,
        )?;
    }
    let mut total = 0u64;
    for skill in skills {
        append_dir(
            &mut builder,
            &skill.path,
            &format!("skills/{}", skill.name),
            &mut total,
        )?;
    }
    builder
        .into_inner()
        .map_err(|e| format!("falha ao montar o pacote: {e}"))
}

fn append_bytes(
    builder: &mut tar::Builder<Vec<u8>>,
    name: &str,
    data: &[u8],
    mode: u32,
) -> Result<(), String> {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(mode);
    header.set_mtime(0);
    header.set_entry_type(tar::EntryType::Regular);
    builder
        .append_data(&mut header, name, data)
        .map_err(|e| format!("falha ao empacotar {name}: {e}"))
}

fn append_dir(
    builder: &mut tar::Builder<Vec<u8>>,
    dir: &Path,
    name: &str,
    total: &mut u64,
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("não foi possível ler {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let child = format!("{name}/{file_name}");
        if path.is_dir() {
            if !SKIP_DIRS.contains(&file_name.as_str()) {
                append_dir(builder, &path, &child, total)?;
            }
        } else if path.is_file() {
            let data = std::fs::read(&path)
                .map_err(|e| format!("não foi possível ler {}: {e}", path.display()))?;
            *total += data.len() as u64;
            if *total > MAX_BUNDLE {
                return Err("as skills marcadas passam de 32 MB".into());
            }
            let mode = if data.starts_with(b"#!") {
                0o755
            } else {
                0o644
            };
            append_bytes(builder, &child, &data, mode)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_descricao() {
        let md = "---\nname: x\ndescription: \"Faz coisas\"\n---\n# X\n";
        assert_eq!(description(md), "Faz coisas");
        assert_eq!(description("# sem cabeçalho"), "");
    }

    #[test]
    fn pacote_tem_manifesto_e_arquivos() {
        let dir = std::env::temp_dir().join(format!("battomic-desk-teste-{}", std::process::id()));
        let skill = dir.join("minha-skill");
        std::fs::create_dir_all(skill.join("scripts")).unwrap();
        std::fs::create_dir_all(skill.join(".git")).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\ndescription: d\n---\n").unwrap();
        std::fs::write(skill.join("scripts").join("run.sh"), "#!/bin/sh\n").unwrap();
        std::fs::write(skill.join(".git").join("HEAD"), "x").unwrap();

        let bytes = bundle(
            &[LocalSkill {
                name: "minha-skill".into(),
                description: String::new(),
                path: skill,
            }],
            &[("do-app", "---\nname: do-app\n---\n")],
        )
        .unwrap();
        let mut archive = tar::Archive::new(bytes.as_slice());
        let mut names: Vec<(String, u32)> = archive
            .entries()
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (
                    e.path().unwrap().to_string_lossy().replace('\\', "/"),
                    e.header().mode().unwrap(),
                )
            })
            .collect();
        names.sort();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            names,
            [
                (".claude-plugin/plugin.json".to_owned(), 0o644),
                ("skills/do-app/SKILL.md".to_owned(), 0o644),
                ("skills/minha-skill/SKILL.md".to_owned(), 0o644),
                ("skills/minha-skill/scripts/run.sh".to_owned(), 0o755),
            ]
        );
    }
}
