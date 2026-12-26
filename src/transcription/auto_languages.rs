//! Labs › Only my languages: a dictation on Auto names the languages the
//! person speaks as Soniox's hints (#1330).

use super::models::AUTO_LANGUAGE;

/// The languages `raw` lists, for `hex settings set labs.auto_languages` and
/// `hex model use --language en,es`: a JSON list or a comma list of codes,
/// trimmed, lowercased, and each once. Auto and codes Hex doesn't know are
/// refused.
pub(crate) fn parse_list(raw: &str) -> Result<Vec<String>, String> {
    let raw = raw.trim();
    let codes: Vec<String> = if raw.starts_with('[') {
        serde_json::from_str(raw).map_err(|error| error.to_string())?
    } else {
        raw.split(',').map(str::to_owned).collect()
    };
    let mut list = Vec::new();
    for code in codes {
        let code = code.trim().to_ascii_lowercase();
        if code.is_empty() {
            continue;
        }
        if code == AUTO_LANGUAGE {
            return Err("list the languages Auto picks among, not auto itself".into());
        }
        let Some(known) = super::models::known_language(&code) else {
            return Err(format!(
                "unknown language `{code}`; use language codes such as en, es, de"
            ));
        };
        if !list.iter().any(|listed| listed == known) {
            list.push(known.to_owned());
        }
    }
    Ok(list)
}
