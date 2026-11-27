//! Build orchestration. Source mutations always run inside one locked session.
mod graph;

use crate::{
    config::{ResolvedLanguage, SiteConfig},
    content::{self, Include, TypstCompiler},
    locale::Locale,
    site::{self, PublishedLanguage},
    storage::{BuildLock, Publication},
};
use anyhow::{Context, Result, bail};
use blog_ranges::{TextRange, Utf16};
use graph::ArticleGraph;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub use crate::content::BuiltPost;

pub struct BuildResult {
    pub config: SiteConfig,
    /// Posts for the default language (all posts in single-language mode).
    pub posts: BTreeMap<String, BuiltPost>,
    /// Posts for non-default languages, keyed by language slug.
    pub translations: BTreeMap<String, BTreeMap<String, BuiltPost>>,
    pub languages: Vec<ResolvedLanguage>,
}

impl BuildResult {
    fn resolve_language(&self, selector: Option<&str>) -> Option<&ResolvedLanguage> {
        match selector.filter(|value| !value.is_empty()) {
            None => self.languages.iter().find(|lang| lang.is_default),
            Some(selector) => self
                .languages
                .iter()
                .find(|lang| lang.slug == selector || lang.code.eq_ignore_ascii_case(selector)),
        }
    }

    pub fn posts_for(&self, language: Option<&str>) -> Option<&BTreeMap<String, BuiltPost>> {
        let lang = self.resolve_language(language)?;
        if lang.is_default {
            Some(&self.posts)
        } else {
            self.translations.get(&lang.slug)
        }
    }

    pub fn posts_for_mut(
        &mut self,
        language: Option<&str>,
    ) -> Option<&mut BTreeMap<String, BuiltPost>> {
        let lang = self.resolve_language(language)?.clone();
        if lang.is_default {
            Some(&mut self.posts)
        } else {
            self.translations.get_mut(&lang.slug)
        }
    }

    pub fn all_posts(&self) -> impl Iterator<Item = &BuiltPost> {
        self.posts
            .values()
            .chain(self.translations.values().flat_map(BTreeMap::values))
    }
}

#[derive(Default, Clone, Copy)]
pub struct BuildOptions {
    pub drafts: bool,
    pub mode: BuildMode,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum BuildMode {
    Check,
    #[default]
    Publish,
    Preview,
}

impl BuildOptions {
    pub const fn preview() -> Self {
        Self {
            drafts: true,
            mode: BuildMode::Preview,
        }
    }
}

pub fn build(root: &Path, options: BuildOptions) -> Result<BuildResult> {
    BuildSession::acquire(root)?.build(options)
}

pub fn register(
    root: &Path,
    result: &mut BuildResult,
    article: &str,
    revision: &str,
    range: TextRange<Utf16>,
) -> Result<Include> {
    register_in_language(root, result, None, article, revision, range)
}

pub fn register_in_language(
    root: &Path,
    result: &mut BuildResult,
    language: Option<&str>,
    article: &str,
    revision: &str,
    range: TextRange<Utf16>,
) -> Result<Include> {
    let session = BuildSession::acquire(root)?;
    *result = session.build(BuildOptions::preview())?;
    let post = result
        .posts_for_mut(language)
        .context("Language not found")?
        .get_mut(article)
        .context("Article not found")?;
    if post.body.revision() != revision {
        bail!("The page has changed; refresh it and select the range again");
    }
    let reference = post.state.register_utf16(range)?;
    content::save_state(&post.path, &post.state)?;
    // Keep the lock across both builds so the published snapshot includes the
    // registered range, and another process cannot observe a half-finished edit.
    *result = session.build(BuildOptions::preview())?;
    Ok(Include {
        reference,
        receipt: None,
    })
}

/// Reconcile compacted reference snapshots against manually resolved article
/// source. The default checks the result; --write saves only after validation.
pub fn recover_state(
    root: &Path,
    path: &Path,
    from: &[std::path::PathBuf],
    write: bool,
) -> Result<crate::state::RecoveryReport> {
    use crate::state::{self, SourceEdit};
    use blog_ranges::RangeDocument;
    let canonical_root = root.canonicalize()?;
    let root = canonical_root.as_path();
    let session = BuildSession::acquire(root)?;
    let path = root
        .join(path)
        .canonicalize()
        .context("Article file not found")?;
    let config = SiteConfig::load(root)?;
    let content_root = root.join(&config.content).canonicalize()?;
    if !path.starts_with(content_root) {
        bail!("Recovery target must be inside the configured content directory");
    }
    let original = std::fs::read_to_string(&path)?;
    let body = state::article_body(&original)?.to_owned();
    let mut warnings = Vec::new();
    let mut snapshots = match state::parse(&original) {
        Ok((_, snapshots)) => snapshots,
        Err(error) if !from.is_empty() => {
            warnings.push(format!("The current footer could not be decoded: {error}"));
            Vec::new()
        }
        Err(error) => return Err(error),
    };
    for source in from {
        let raw = std::fs::read_to_string(root.join(source))?;
        let (_, additional) = state::parse(&raw)?;
        if additional.is_empty() {
            bail!("No managed state in {}", source.display());
        }
        snapshots.extend(additional);
    }
    let seed = snapshots
        .first()
        .context("No recoverable state; supply --from with an article snapshot")?;
    let initial = RangeDocument::from_snapshot(seed)?;
    let mut edit = SourceEdit::new(root, &path, original)?;
    edit.stage(&content::with_state(&body, &initial)?)?;
    let count = snapshots.len();
    let result = session
        .build_with_recovery(
            BuildOptions {
                drafts: true,
                mode: BuildMode::Check,
            },
            Some((&path, snapshots)),
        )
        .with_context(|| {
            format!(
                "Recovery validation failed; original source preserved at {}",
                edit.backup.display()
            )
        })?;
    let post = result
        .all_posts()
        .find(|post| post.path == path)
        .context("Recovered article was not found")?;
    let report = state::describe(&post.state)?;
    let next = content::with_state(&body, &post.state)?;
    let backup = edit.finish(&next, write)?;
    Ok(state::RecoveryReport {
        file: path,
        written: write,
        backup,
        snapshots_reconciled: count,
        state: report,
        warnings,
    })
}

struct BuildSession<'a> {
    root: &'a Path,
    _lock: BuildLock,
}

impl<'a> BuildSession<'a> {
    fn acquire(root: &'a Path) -> Result<Self> {
        Ok(Self {
            root,
            _lock: BuildLock::acquire(root)?,
        })
    }

    fn build(&self, options: BuildOptions) -> Result<BuildResult> {
        self.build_with_recovery(options, None)
    }

    fn build_with_recovery(
        &self,
        options: BuildOptions,
        recovery: Option<(&Path, Vec<Vec<u8>>)>,
    ) -> Result<BuildResult> {
        let mut config = SiteConfig::load(self.root)?;
        Publication::validate(&self.root.join(&config.output))?;
        if options.mode == BuildMode::Preview {
            config.prefix.clear();
        }

        let mut languages = config.resolved_languages()?;
        let mut locales = Vec::with_capacity(languages.len());
        for lang in &mut languages {
            let locale = Locale::load(self.root, &lang.code)?;
            lang.code = locale.language().to_owned();
            if lang.is_default {
                config.language = lang.code.clone();
            }
            locales.push(locale);
        }

        if config.is_multilingual() {
            validate_multilingual_content_tree(self.root, &config.content, &languages)?;
        }

        let compiler = TypstCompiler::new(self.root)?;
        let canonical = Locale::canonical();
        let mut evaluations = Vec::with_capacity(languages.len());
        for lang in &languages {
            let about = lang
                .about
                .as_ref()
                .map(|path| compiler.compile_page(&self.root.join(path)))
                .transpose()
                .with_context(|| format!("Loading the about page for {}", lang.code))?;
            let mut articles = ArticleGraph::load(
                self.root,
                &lang.content,
                &lang.slug,
                &compiler,
                options.drafts,
                &canonical,
                config.is_multilingual(),
            )?;
            if let Some((path, snapshots)) = &recovery {
                articles.recover(path, snapshots.clone());
            }
            let evaluation = articles.evaluate(about);
            // Persist observed deletions even when a dependent reference is invalid;
            // otherwise a later edit could accidentally revive a deleted range.
            if options.mode != BuildMode::Check {
                evaluation.save_observed_states()?;
            }
            evaluations.push(evaluation);
        }

        let mut contents = Vec::with_capacity(evaluations.len());
        for evaluation in evaluations {
            contents.push(evaluation.validate()?);
        }

        if config.is_multilingual() {
            validate_translation_completeness(&languages, &contents)?;
        }

        if options.mode != BuildMode::Check {
            for (lang, content) in languages.iter().zip(&contents) {
                content.compact_receipts(self.root, lang.about.as_deref())?;
            }
            let published: Vec<_> = languages
                .iter()
                .zip(&contents)
                .zip(&locales)
                .map(|((language, content), text)| PublishedLanguage {
                    language,
                    posts: &content.posts,
                    about: content.about.as_ref(),
                    text,
                })
                .collect();
            site::publish(
                self.root,
                &config,
                &published,
                options.mode == BuildMode::Preview,
            )?;
        }

        let mut posts = BTreeMap::new();
        let mut translations = BTreeMap::new();
        for (lang, content) in languages.iter().zip(contents) {
            if lang.is_default {
                posts = content.posts;
            } else {
                translations.insert(lang.slug.clone(), content.posts);
            }
        }
        Ok(BuildResult {
            config,
            posts,
            translations,
            languages,
        })
    }
}

fn validate_multilingual_content_tree(
    root: &Path,
    content: &str,
    languages: &[ResolvedLanguage],
) -> Result<()> {
    let base = root.join(content);
    if !base.exists() {
        return Ok(());
    }
    let allowed: Vec<_> = languages
        .iter()
        .map(|lang| root.join(&lang.content))
        .collect();
    for entry in walkdir::WalkDir::new(&base).sort_by_file_name() {
        let entry = entry?;
        if entry.file_type().is_symlink() {
            bail!(
                "Symbolic links are not supported in the content directory: {}",
                entry.path().display()
            );
        }
        if entry.file_type().is_file()
            && entry.path().extension().is_some_and(|ext| ext == "typ")
            && !allowed.iter().any(|dir| entry.path().starts_with(dir))
        {
            bail!(
                "Multilingual articles must live inside a configured language directory under {content}: {}",
                entry.path().display()
            );
        }
    }
    Ok(())
}

fn validate_translation_completeness(
    languages: &[ResolvedLanguage],
    contents: &[graph::ResolvedContent],
) -> Result<()> {
    let all_ids: BTreeSet<&str> = contents
        .iter()
        .flat_map(|content| content.posts.keys().map(String::as_str))
        .collect();
    let mut missing = Vec::new();
    for (lang, content) in languages.iter().zip(contents) {
        for &id in &all_ids {
            if !content.posts.contains_key(id) {
                missing.push(format!("{id} (missing in {})", lang.code));
            }
        }
    }
    if !missing.is_empty() {
        bail!("Incomplete article translations: {}", missing.join(", "));
    }
    Ok(())
}
