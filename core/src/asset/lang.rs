//! The file extension and the media type the data of a language is kept with (fileExtByLang,
//! contentTypeByLang of plugin/doc-asset-store.ts).

const LANG_CODE_LIST: [(&str, &str); 35] = [
    ("text", "txt"), ("txt", "txt"), ("plaintext", "txt"), ("plain", "txt"),
    ("python", "py"), ("py", "py"), ("bash", "sh"), ("sh", "sh"), ("shell", "sh"), ("zsh", "sh"), ("powershell", "ps1"), ("ps1", "ps1"),
    ("javascript", "js"), ("jsx", "jsx"), ("typescript", "ts"), ("tsx", "tsx"), ("sql", "sql"), ("go", "go"), ("rust", "rs"), ("java", "java"),
    ("c", "c"), ("cpp", "cpp"), ("csharp", "cs"), ("cs", "cs"), ("kotlin", "kt"), ("swift", "swift"), ("ruby", "rb"), ("php", "php"),
    ("xml", "xml"), ("toml", "toml"), ("ini", "ini"), ("diff", "diff"), ("dockerfile", "dockerfile"),
    ("latex", "tex"), ("tex", "tex"),
];

const LANG_OTHER_LIST: [(&str, &str, &str); 14] = [
    ("", "txt", "text/plain"),
    ("yaml", "yaml", "text/yaml"),
    ("yml", "yaml", "text/yaml"),
    ("json", "json", "application/json"),
    ("md", "md", "text/markdown"),
    ("markdown", "md", "text/markdown"),
    ("mdx", "mdx", "text/mdx"),
    ("html", "html", "text/html"),
    ("css", "css", "text/css"),
    ("js", "js", "text/javascript"),
    ("ts", "ts", "text/typescript"),
    ("csv", "csv", "text/csv"),
    ("mermaid", "mmd", "text/plain"),
    ("xml", "xml", "application/xml"),
];

/// the extension the version files of a language get; None for a language the layer does not know
pub fn file_ext_of_lang(lang: &str) -> Option<&'static str> {
    LANG_OTHER_LIST.iter().find(|one| one.0 == lang).map(|one| one.1).or_else(|| LANG_CODE_LIST.iter().find(|one| one.0 == lang).map(|one| one.1))
}

/// the media type of a language; None for a language the layer does not know
pub fn content_type_of_lang(lang: &str) -> Option<&'static str> {
    LANG_OTHER_LIST.iter().find(|one| one.0 == lang).map(|one| one.2).or_else(|| LANG_CODE_LIST.iter().find(|one| one.0 == lang).map(|_| "text/plain"))
}

/// a language as it is kept: trimmed, lowercase; "asset" names a reference, never data
pub fn lang_normalize(lang: &str) -> Result<String, String> {
    let text = lang.trim().to_lowercase();
    if text == "asset" {
        return Err("lang \"asset\" names a reference, not data".to_string());
    }
    Ok(text)
}

/// an extension as it is kept: no dot, lowercase, letters and digits alone
pub fn file_ext_normalize(file_ext: &str) -> String {
    file_ext.trim().trim_start_matches('.').to_lowercase().chars().filter(|one| one.is_ascii_digit() || one.is_ascii_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_their_files() {
        assert_eq!(file_ext_of_lang("yaml"), Some("yaml"));
        assert_eq!(content_type_of_lang("yaml"), Some("text/yaml"));
        assert_eq!(file_ext_of_lang("python"), Some("py"));
        assert_eq!(content_type_of_lang("python"), Some("text/plain"));
        assert_eq!(content_type_of_lang("xml"), Some("application/xml"));
        assert_eq!(file_ext_of_lang(""), Some("txt"));
        assert_eq!(file_ext_of_lang("nope"), None);
        assert_eq!(file_ext_normalize(".PNG"), "png");
        assert!(lang_normalize("asset").is_err());
    }
}
