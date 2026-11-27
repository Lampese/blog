//! Publish a resolved article graph as pages, assets, and machine-readable indexes.
mod assets;
mod indexes;
mod manifest;
mod pages;

use crate::{
    config::{ResolvedLanguage, SiteConfig},
    content::{BuiltPost, Page, PostMeta},
    dom::Expanded,
    fingerprint::digest,
    locale::Locale,
    storage::Publication,
};
use anyhow::Result;
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};

pub(crate) struct PublishedLanguage<'a> {
    pub language: &'a ResolvedLanguage,
    pub posts: &'a BTreeMap<String, BuiltPost>,
    pub about: Option<&'a Page<Expanded>>,
    pub text: &'a Locale,
}

#[derive(Serialize)]
struct PostView<'a> {
    #[serde(flatten)]
    meta: &'a PostMeta,
    url: String,
    canonical: String,
    minutes: usize,
    tag_links: Vec<(String, String)>,
}

pub(super) fn post_url(config: &SiteConfig, lang_slug: &str, id: &str) -> String {
    format!("{}/posts/{id}/", config.url_prefix(lang_slug))
}

fn tag_url(config: &SiteConfig, lang_slug: &str, tag: &str) -> String {
    format!(
        "{}/tags/{}/",
        config.url_prefix(lang_slug),
        &digest(tag)[..12]
    )
}

fn view<'a>(config: &SiteConfig, lang_slug: &str, post: &'a BuiltPost) -> PostView<'a> {
    PostView {
        meta: &post.meta,
        url: post_url(config, lang_slug, &post.meta.id),
        canonical: format!(
            "{}/posts/{}/",
            config.canonical_base(lang_slug),
            post.meta.id
        ),
        minutes: post.body.text().chars().count().div_ceil(450).max(1),
        tag_links: post
            .meta
            .tags
            .iter()
            .map(|tag| (tag.clone(), tag_url(config, lang_slug, tag)))
            .collect(),
    }
}

pub(super) fn output_path(lang_slug: &str, relative: &str) -> String {
    if lang_slug.is_empty() {
        relative.to_owned()
    } else {
        format!("{lang_slug}/{relative}")
    }
}

struct Catalog<'a> {
    language: &'a ResolvedLanguage,
    about: Option<&'a Page<Expanded>>,
    ordered: Vec<&'a BuiltPost>,
    text: &'a Locale,
}

impl<'a> Catalog<'a> {
    fn new(published: &PublishedLanguage<'a>) -> Self {
        let mut ordered: Vec<_> = published.posts.values().collect();
        ordered.sort_by(|a, b| {
            b.meta
                .date
                .cmp(&a.meta.date)
                .then(a.meta.id.cmp(&b.meta.id))
        });
        Self {
            language: published.language,
            about: published.about,
            ordered,
            text: published.text,
        }
    }
}

pub(crate) fn publish(
    root: &Path,
    config: &SiteConfig,
    languages: &[PublishedLanguage<'_>],
    preview: bool,
) -> Result<()> {
    let output = Publication::new(root, &config.output)?;
    let catalogs: Vec<_> = languages.iter().map(Catalog::new).collect();
    let styles = languages.iter().flat_map(|language| {
        language
            .posts
            .values()
            .map(|post| post.body.styles())
            .chain(language.about.map(|page| page.body.styles()))
    });
    let locale_entries: Vec<_> = languages
        .iter()
        .map(|language| (language.language.slug.as_str(), language.text))
        .collect();
    let assets = assets::Assets::load(root, styles, &locale_entries)?;
    pages::write(root, &output, config, &catalogs, &assets, preview)?;
    assets.write(&output)?;
    indexes::write(&output, config, &catalogs)?;
    output.copy_static(&root.join("static"))?;
    output.commit()
}
