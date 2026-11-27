//! HTML templates consume view models; they do not load or mutate article state.
use super::{Catalog, assets::Assets, manifest, output_path, view};
use crate::{
    config::{ResolvedLanguage, SiteConfig},
    content::Section,
    fingerprint::digest,
    storage::{Publication, read_text_override},
};
use anyhow::{Context, Result};
use minijinja::{Environment, context, value::Kwargs};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Serialize)]
struct SiteView<'a> {
    title: &'a str,
    description: &'a str,
    author: &'a str,
    language: &'a str,
    prefix: &'a str,
    lang_prefix: String,
    lang_slug: &'a str,
}

impl<'a> SiteView<'a> {
    fn new(config: &'a SiteConfig, language: &'a ResolvedLanguage) -> Self {
        Self {
            title: &language.title,
            description: &language.description,
            author: &language.author,
            language: &language.code,
            prefix: &config.prefix,
            lang_prefix: config.url_prefix(&language.slug),
            lang_slug: &language.slug,
        }
    }
}

#[derive(Serialize)]
struct LanguageLink {
    code: String,
    slug: String,
    label: String,
    url: String,
    href: String,
    current: bool,
}

pub(super) fn write(
    root: &Path,
    output: &Publication,
    config: &SiteConfig,
    catalogs: &[Catalog<'_>],
    assets: &Assets,
    preview: bool,
) -> Result<()> {
    let templates = load_templates(root)?;

    for catalog in catalogs {
        write_language(
            output, config, catalog, catalogs, assets, &templates, preview,
        )?;
    }

    let default_catalog = catalogs
        .iter()
        .find(|catalog| catalog.language.is_default)
        .context("No default language configured")?;

    if config.is_multilingual() {
        write_language_router(output, config, default_catalog, catalogs)?;
    }

    let default_env = build_environment(default_catalog, assets, &templates, preview)?;
    let default_site = SiteView::new(config, default_catalog.language);
    let lang_links = language_links(config, catalogs, &default_catalog.language.slug, |_| {
        String::new()
    });
    output.write(
        "404.html",
        default_env.get_template("404.html")?.render(context!(
            site => default_site,
            lang_links => lang_links,
            title => default_catalog.text.text("not_found")?,
            description => default_catalog.text.text("not_found")?,
        ))?,
    )?;
    Ok(())
}

fn load_templates(root: &Path) -> Result<Vec<(&'static str, String)>> {
    let mut loaded = Vec::new();
    for (name, fallback) in [
        (
            "base.html",
            include_str!("../../../../assets/templates/base.html"),
        ),
        (
            "home.html",
            include_str!("../../../../assets/templates/home.html"),
        ),
        (
            "list.html",
            include_str!("../../../../assets/templates/list.html"),
        ),
        (
            "article-list.html",
            include_str!("../../../../assets/templates/article-list.html"),
        ),
        (
            "post.html",
            include_str!("../../../../assets/templates/post.html"),
        ),
        (
            "page.html",
            include_str!("../../../../assets/templates/page.html"),
        ),
        (
            "contents.html",
            include_str!("../../../../assets/templates/contents.html"),
        ),
        (
            "404.html",
            include_str!("../../../../assets/templates/404.html"),
        ),
    ] {
        let source = read_text_override(root, &format!("assets/templates/{name}"), fallback)?;
        loaded.push((name, source));
    }
    Ok(loaded)
}

fn build_environment(
    catalog: &Catalog<'_>,
    assets: &Assets,
    templates: &[(&'static str, String)],
    preview: bool,
) -> Result<Environment<'static>> {
    let mut env = Environment::new();
    env.add_global("development", preview);
    env.add_global("has_about", catalog.about.is_some());
    env.add_global("locale_json", catalog.text.script_data()?);
    let locale = catalog.text.clone();
    env.add_function(
        "t",
        move |key: String, kwargs: Kwargs| -> Result<String, minijinja::Error> {
            let arguments = kwargs
                .args()
                .map(|name| {
                    Ok((
                        name.to_owned(),
                        kwargs.get::<minijinja::Value>(name)?.to_string(),
                    ))
                })
                .collect::<Result<BTreeMap<_, _>, minijinja::Error>>()?;
            locale.format(&key, &arguments).map_err(|error| {
                minijinja::Error::new(minijinja::ErrorKind::InvalidOperation, error.to_string())
            })
        },
    );
    env.add_global(
        "asset_versions",
        minijinja::Value::from_serialize(&assets.versions),
    );
    for (name, source) in templates {
        env.add_template_owned((*name).to_owned(), source.clone())?;
    }
    Ok(env)
}

fn language_links(
    config: &SiteConfig,
    catalogs: &[Catalog<'_>],
    current_slug: &str,
    route: impl Fn(&Catalog<'_>) -> String,
) -> Vec<LanguageLink> {
    if !config.is_multilingual() {
        return Vec::new();
    }
    catalogs
        .iter()
        .map(|cat| {
            let suffix = route(cat);
            LanguageLink {
                code: cat.language.code.clone(),
                slug: cat.language.slug.clone(),
                label: cat.language.label.clone(),
                url: format!("{}/{suffix}", config.url_prefix(&cat.language.slug)),
                href: format!("{}/{suffix}", config.canonical_base(&cat.language.slug)),
                current: cat.language.slug == current_slug,
            }
        })
        .collect()
}

fn write_language(
    output: &Publication,
    config: &SiteConfig,
    catalog: &Catalog<'_>,
    catalogs: &[Catalog<'_>],
    assets: &Assets,
    templates: &[(&'static str, String)],
    preview: bool,
) -> Result<()> {
    let env = build_environment(catalog, assets, templates, preview)?;
    let slug = catalog.language.slug.as_str();
    let site = SiteView::new(config, catalog.language);
    let canonical_base = config.canonical_base(slug);
    let (playground_path, playground_version) = assets.playground(slug);

    let ordered = &catalog.ordered;
    let views: Vec<_> = ordered.iter().map(|p| view(config, slug, p)).collect();
    let tech_posts: Vec<_> = views
        .iter()
        .filter(|post| post.meta.section == Section::Tech)
        .collect();
    let literature_posts: Vec<_> = views
        .iter()
        .filter(|post| post.meta.section == Section::Literature)
        .collect();
    let render = |template: &str, context: minijinja::Value| -> Result<String> {
        Ok(env.get_template(template)?.render(context)?)
    };

    let home_links = language_links(config, catalogs, slug, |_| String::new());
    let home_x_default = config
        .is_multilingual()
        .then(|| format!("{}/", config.base_url.trim_end_matches('/')));
    output.write(
        output_path(slug, "index.html"),
        render(
            "home.html",
            context!(
                site => site,
                lang_links => home_links,
                alternates => home_links,
                default_alternate => home_x_default,
                posts => views,
                tech_posts => tech_posts,
                literature_posts => literature_posts,
                title => catalog.language.title,
                description => catalog.language.description,
                canonical => format!("{canonical_base}/"),
            ),
        )?,
    )?;

    let articles_links = language_links(config, catalogs, slug, |_| "articles/".to_owned());
    let articles_x_default = articles_links
        .iter()
        .zip(catalogs)
        .find(|(_, cat)| cat.language.is_default)
        .map(|(link, _)| link.href.clone());
    output.write(
        output_path(slug, "articles/index.html"),
        render(
            "home.html",
            context!(
                site => site,
                lang_links => articles_links,
                alternates => articles_links,
                default_alternate => articles_x_default,
                posts => views,
                tech_posts => tech_posts,
                literature_posts => literature_posts,
                title => catalog.text.text("articles")?,
                description => catalog.language.description,
                canonical => format!("{canonical_base}/articles/"),
            ),
        )?,
    )?;

    let tags: BTreeSet<_> = ordered.iter().flat_map(|p| p.meta.tags.iter()).collect();
    for tag in &tags {
        let tagged: Vec<_> = ordered
            .iter()
            .filter(|p| p.meta.tags.contains(tag))
            .map(|p| view(config, slug, p))
            .collect();
        output.write(
            output_path(slug, &format!("tags/{}/index.html", &digest(tag)[..12])),
            render(
                "list.html",
                context!(
                    site => site,
                    lang_links => home_links,
                    posts => tagged,
                    title => tag,
                    description => catalog.text.format("tag_description", &BTreeMap::from([("tag".to_owned(), tag.to_string())]))?,
                    canonical => format!("{canonical_base}/tags/{}/", &digest(tag)[..12]),
                ),
            )?,
        )?;
    }

    for (index, post) in ordered.iter().enumerate() {
        let manifest = manifest::write(output, config, slug, post)?;
        let newer = index.checked_sub(1).map(|i| view(config, slug, ordered[i]));
        let older = ordered.get(index + 1).map(|p| view(config, slug, p));
        let prepared = post.body.prepare(
            catalog.text,
            playground_path,
            playground_version,
            &config.prefix,
        )?;
        let post_links = language_links(config, catalogs, slug, |_| {
            format!("posts/{}/", post.meta.id)
        });
        let post_x_default = post_links
            .iter()
            .zip(catalogs)
            .find(|(_, cat)| cat.language.is_default)
            .map(|(link, _)| link.href.clone());
        output.write(
            output_path(slug, &format!("posts/{}/index.html", post.meta.id)),
            render(
                "post.html",
                context!(
                    site => site,
                    lang_links => post_links,
                    alternates => post_links,
                    default_alternate => post_x_default,
                    post => view(config, slug, post),
                    title => post.meta.title,
                    description => post.meta.summary,
                    canonical => format!("{canonical_base}/posts/{}/", post.meta.id),
                    content => prepared.html,
                    sections => prepared.sections,
                    manifest => manifest,
                    newer => newer,
                    older => older,
                ),
            )?,
        )?;
    }

    if let Some(page) = catalog.about {
        let prepared = page.body.prepare(
            catalog.text,
            playground_path,
            playground_version,
            &config.prefix,
        )?;
        let about_links = language_links(config, catalogs, slug, |cat| {
            if cat.about.is_some() {
                "about/".to_owned()
            } else {
                String::new()
            }
        });
        let about_alternates: Vec<_> = about_links
            .iter()
            .zip(catalogs)
            .filter(|(_, cat)| cat.about.is_some())
            .map(|(link, _)| link)
            .collect();
        let about_x_default = about_links
            .iter()
            .zip(catalogs)
            .find(|(_, cat)| cat.language.is_default && cat.about.is_some())
            .map(|(link, _)| link.href.clone());
        output.write(
            output_path(slug, "about/index.html"),
            render(
                "page.html",
                context!(
                    site => site,
                    lang_links => about_links,
                    alternates => about_alternates,
                    default_alternate => about_x_default,
                    is_about => true,
                    standalone_page => true,
                    title => page.meta.title,
                    description => if page.meta.summary.is_empty() { &catalog.language.description } else { &page.meta.summary },
                    summary => page.meta.summary,
                    canonical => format!("{canonical_base}/about/"),
                    content => prepared.html,
                    sections => prepared.sections,
                ),
            )?,
        )?;
    }

    Ok(())
}

fn write_language_router(
    output: &Publication,
    config: &SiteConfig,
    default: &Catalog<'_>,
    catalogs: &[Catalog<'_>],
) -> Result<()> {
    let esc_text = |s: &str| html_escape::encode_text(s).into_owned();
    let esc_attr = |s: &str| html_escape::encode_double_quoted_attribute(s).into_owned();
    let default_url = format!("{}/", config.url_prefix(&default.language.slug));
    let default_canonical = format!("{}/", config.canonical_base(&default.language.slug));
    let root_canonical = format!("{}/", config.base_url.trim_end_matches('/'));

    let entries: Vec<_> = catalogs
        .iter()
        .map(|cat| {
            let primary = cat
                .language
                .code
                .split('-')
                .next()
                .unwrap_or(&cat.language.code)
                .to_ascii_lowercase();
            serde_json::json!({
                "code": cat.language.code,
                "slug": cat.language.slug,
                "primary": primary,
                "url": format!("{}/", config.url_prefix(&cat.language.slug)),
            })
        })
        .collect();
    let entries_json = serde_json::to_string(&entries)?.replace('<', "\\u003c");
    let default_url_json = serde_json::to_string(&default_url)?.replace('<', "\\u003c");

    let mut alternates = String::new();
    let mut links = String::new();
    for cat in catalogs {
        let href = format!("{}/", config.canonical_base(&cat.language.slug));
        let url = format!("{}/", config.url_prefix(&cat.language.slug));
        alternates.push_str(&format!(
            "  <link rel=\"alternate\" hreflang=\"{}\" href=\"{}\">\n",
            esc_attr(&cat.language.code),
            esc_attr(&href)
        ));
        links.push_str(&format!(
            "<li><a href=\"{}\" lang=\"{}\" hreflang=\"{}\">{}</a></li>",
            esc_attr(&url),
            esc_attr(&cat.language.code),
            esc_attr(&cat.language.code),
            esc_text(&cat.language.label)
        ));
    }
    alternates.push_str(&format!(
        "  <link rel=\"alternate\" hreflang=\"x-default\" href=\"{}\">\n",
        esc_attr(&root_canonical)
    ));

    let html = format!(
        r##"<!doctype html>
<html lang="{lang}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{title}</title>
  <meta name="description" content="{description}">
  <meta name="color-scheme" content="light">
  <meta name="theme-color" content="#f8f7f3">
  <link rel="canonical" href="{default_canonical}">
{alternates}  <script>
    (() => {{
      const languages = {entries_json};
      const fallback = {default_url_json};
      const match = raw => {{
        if (!raw) return null;
        const tag = String(raw).trim().toLowerCase().replace(/_/g, '-');
        const primary = tag.split('-')[0];
        return languages.find(l => l.code.toLowerCase() === tag || l.slug === tag)
          || languages.find(l => l.primary === primary)
          || null;
      }};
      let chosen = null;
      try {{ chosen = match(localStorage.getItem('blog-language')); }} catch {{}}
      if (!chosen) {{
        const prefs = Array.isArray(navigator.languages) && navigator.languages.length
          ? navigator.languages : [navigator.language];
        for (const pref of prefs) {{ chosen = match(pref); if (chosen) break; }}
      }}
      location.replace((chosen ? chosen.url : fallback) + location.search + location.hash);
    }})();
  </script>
  <noscript><meta http-equiv="refresh" content="0; url={default_url_attr}"></noscript>
  <style>
    :root{{color:#252620;background:#f8f7f3;font-family:system-ui,sans-serif}}
    body{{margin:0;min-height:100dvh;display:grid;place-items:center}}
    main{{text-align:center;padding:2rem}}
    h1{{font-weight:400;font-size:1.5rem;margin:0 0 1rem}}
    ul{{list-style:none;padding:0;margin:0;display:flex;gap:1.5rem;justify-content:center}}
    a{{color:inherit;text-underline-offset:.22em}}
  </style>
</head>
<body>
  <main>
    <h1>{title}</h1>
    <ul>{links}</ul>
  </main>
</body>
</html>
"##,
        lang = esc_attr(&default.language.code),
        title = esc_text(&default.language.title),
        description = esc_attr(&default.language.description),
        default_canonical = esc_attr(&default_canonical),
        alternates = alternates,
        entries_json = entries_json,
        default_url_json = default_url_json,
        default_url_attr = esc_attr(&default_url),
        links = links,
    );
    output.write("index.html", html)
}
