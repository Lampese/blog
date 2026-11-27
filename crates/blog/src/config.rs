use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path, PathBuf},
};
use unic_langid::LanguageIdentifier;

const RESERVED_SLUGS: &[&str] = &["assets", "posts", "tags", "articles", "about", "_blog"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanguageConfig {
    pub code: String,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResolvedLanguage {
    pub code: String,
    pub slug: String,
    pub label: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub content: String,
    pub about: Option<String>,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteConfig {
    pub title: String,
    pub description: String,
    pub author: String,
    pub base_url: String,
    pub language: String,
    pub content: String,
    pub about: Option<String>,
    pub output: String,
    #[serde(default)]
    pub languages: Vec<LanguageConfig>,
    #[serde(skip_deserializing)]
    pub prefix: String,
}
impl Default for SiteConfig {
    fn default() -> Self {
        Self {
            title: "Notes".into(),
            description: "Notes on technology, mathematics, and everyday ideas.".into(),
            author: "Author".into(),
            base_url: "https://example.com".into(),
            language: "zh-CN".into(),
            content: "content/posts".into(),
            about: None,
            output: "_site".into(),
            languages: Vec::new(),
            prefix: String::new(),
        }
    }
}
impl SiteConfig {
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join("site.toml");
        let mut config: Self = toml::from_str(
            &fs::read_to_string(&path).with_context(|| format!("Reading {}", path.display()))?,
        )?;
        safe_relative(&config.content)?;
        safe_relative(&config.output)?;
        if let Some(about) = &config.about {
            validate_about_path(about, &config.content)?;
        }
        let languages = config.resolved_languages()?;
        let output = Path::new(&config.output);
        for protected in [
            config.content.as_str(),
            "crates",
            "typst",
            "assets",
            "static",
            ".git",
            ".github",
            "target",
            ".blog",
        ]
        .into_iter()
        .chain(config.about.as_deref())
        .chain(languages.iter().filter_map(|lang| lang.about.as_deref()))
        {
            let path = Path::new(protected);
            if path.starts_with(output) || output.starts_with(path) {
                bail!(
                    "The output directory must not overlap project files: {}",
                    config.output
                );
            }
        }
        let uri: axum::http::Uri = config
            .base_url
            .parse()
            .context("base_url is not a valid URL")?;
        if !matches!(uri.scheme_str(), Some("https" | "http"))
            || uri.authority().is_none()
            || uri.query().is_some()
            || config.base_url.contains('#')
        {
            bail!("base_url must be an http(s) URL with a host and no query or fragment");
        }
        config.prefix = uri.path().trim_end_matches('/').to_owned();
        Ok(config)
    }

    pub fn is_multilingual(&self) -> bool {
        !self.languages.is_empty()
    }

    pub fn url_prefix(&self, lang_slug: &str) -> String {
        if lang_slug.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}/{lang_slug}", self.prefix)
        }
    }

    pub fn canonical_base(&self, lang_slug: &str) -> String {
        let base = self.base_url.trim_end_matches('/');
        if lang_slug.is_empty() {
            base.to_owned()
        } else {
            format!("{base}/{lang_slug}")
        }
    }

    pub fn resolved_languages(&self) -> Result<Vec<ResolvedLanguage>> {
        if self.languages.is_empty() {
            return Ok(vec![ResolvedLanguage {
                code: self.language.clone(),
                slug: String::new(),
                label: self.language.clone(),
                title: self.title.clone(),
                description: self.description.clone(),
                author: self.author.clone(),
                content: self.content.clone(),
                about: self.about.clone(),
                is_default: true,
            }]);
        }

        let default_id: LanguageIdentifier = self
            .language
            .parse()
            .context("language must be a valid language tag, such as en or zh-CN")?;
        let default_code = default_id.to_string();
        let mut seen_codes = BTreeSet::new();
        let mut seen_slugs = BTreeSet::new();
        let mut resolved = Vec::with_capacity(self.languages.len());
        let mut has_default = false;

        for entry in &self.languages {
            let id: LanguageIdentifier = entry.code.parse().with_context(|| {
                format!(
                    "Invalid language code '{}'; expected a BCP 47 tag such as en or zh-CN",
                    entry.code
                )
            })?;
            let code = id.to_string();
            if !seen_codes.insert(code.clone()) {
                bail!("Duplicate language code in [[languages]]: {code}");
            }
            let slug = entry
                .slug
                .clone()
                .unwrap_or_else(|| code.to_ascii_lowercase());
            if !valid_id(&slug) || RESERVED_SLUGS.contains(&slug.as_str()) {
                bail!("Invalid or reserved language slug: {slug}");
            }
            if !seen_slugs.insert(slug.clone()) {
                bail!("Duplicate language slug in [[languages]]: {slug}");
            }
            let about = entry.about.clone().or_else(|| self.about.clone());
            if let Some(about_path) = &about {
                validate_about_path(about_path, &self.content)?;
            }
            let is_default = code == default_code;
            if is_default {
                has_default = true;
            }
            let label = entry
                .label
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| code.clone());
            resolved.push(ResolvedLanguage {
                code,
                content: format!("{}/{slug}", self.content.trim_end_matches('/')),
                slug,
                label,
                title: entry.title.clone().unwrap_or_else(|| self.title.clone()),
                description: entry
                    .description
                    .clone()
                    .unwrap_or_else(|| self.description.clone()),
                author: entry.author.clone().unwrap_or_else(|| self.author.clone()),
                about,
                is_default,
            });
        }

        if !has_default {
            bail!(
                "Default language '{}' must be listed in [[languages]]",
                default_code
            );
        }
        Ok(resolved)
    }
}

fn validate_about_path(about: &str, content: &str) -> Result<()> {
    let path = safe_relative(about)?;
    if path.starts_with(content) || path.extension().is_none_or(|ext| ext != "typ") {
        bail!("The about page must be a .typ file outside the article directory");
    }
    Ok(())
}
pub fn safe_relative(value: &str) -> Result<PathBuf> {
    let path = Path::new(value);
    if value.is_empty() || !path.components().all(|c| matches!(c, Component::Normal(_))) {
        bail!("The path must be relative to the project root: {value}");
    }
    Ok(path.to_owned())
}
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
