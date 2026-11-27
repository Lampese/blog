//! Search, RSS, sitemap, and crawler files share one chronological catalog per language.
use super::{Catalog, output_path, post_url};
use crate::{config::SiteConfig, storage::Publication};
use anyhow::Result;
use chrono::{DateTime, Utc};

pub(super) fn write(
    output: &Publication,
    config: &SiteConfig,
    catalogs: &[Catalog<'_>],
) -> Result<()> {
    let esc = |s: &str| html_escape::encode_safe(s).into_owned();

    for catalog in catalogs {
        let slug = catalog.language.slug.as_str();
        let ordered = &catalog.ordered;
        let search: Vec<_> = ordered
            .iter()
            .map(|p| {
                serde_json::json!({
                    "title": p.meta.title,
                    "summary": p.meta.summary,
                    "tags": p.meta.tags,
                    "text": p.body.text(),
                    "url": post_url(config, slug, &p.meta.id),
                })
            })
            .collect();
        output.write(
            output_path(slug, "search.json"),
            serde_json::to_string(&search)?,
        )?;

        let canonical_base = config.canonical_base(slug);
        let channel_link = if slug.is_empty() {
            config.base_url.clone()
        } else {
            format!("{canonical_base}/")
        };
        let mut feed = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>{}</title><link>{}</link><description>{}</description><language>{}</language>",
            esc(&catalog.language.title),
            esc(&channel_link),
            esc(&catalog.language.description),
            esc(&catalog.language.code),
        );
        for post in ordered {
            let link = format!("{canonical_base}/posts/{}/", post.meta.id);
            let date = DateTime::<Utc>::from_naive_utc_and_offset(
                post.meta.date.and_hms_opt(0, 0, 0).unwrap(),
                Utc,
            )
            .to_rfc2822();
            feed.push_str(&format!(
                "<item><title>{}</title><link>{}</link><guid>{}</guid><pubDate>{}</pubDate><description>{}</description></item>",
                esc(&post.meta.title),
                esc(&link),
                esc(&link),
                date,
                esc(&post.meta.summary)
            ));
        }
        feed.push_str("</channel></rss>");
        output.write(output_path(slug, "feed.xml"), feed)?;
    }

    let mut sitemap = if config.is_multilingual() {
        String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">",
        )
    } else {
        String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">",
        )
    };

    for catalog in catalogs {
        let slug = catalog.language.slug.as_str();
        let canonical_base = config.canonical_base(slug);
        let paths: Vec<String> = std::iter::once(String::new())
            .chain(std::iter::once("articles/".into()))
            .chain(catalog.about.map(|_| "about/".into()))
            .chain(
                catalog
                    .ordered
                    .iter()
                    .map(|p| format!("posts/{}/", p.meta.id)),
            )
            .collect();
        for path in paths {
            let loc = format!("{canonical_base}/{path}");
            sitemap.push_str(&format!("<url><loc>{}</loc>", esc(&loc)));
            if config.is_multilingual() {
                for other in catalogs {
                    if path == "about/" && other.about.is_none() {
                        continue;
                    }
                    let alt_href =
                        format!("{}/{path}", config.canonical_base(&other.language.slug));
                    sitemap.push_str(&format!(
                        "<xhtml:link rel=\"alternate\" hreflang=\"{}\" href=\"{}\"/>",
                        esc(&other.language.code),
                        esc(&alt_href)
                    ));
                }
                let x_default = if path.is_empty() {
                    format!("{}/", config.base_url.trim_end_matches('/'))
                } else if let Some(default) = catalogs.iter().find(|cat| {
                    cat.language.is_default && (path != "about/" || cat.about.is_some())
                }) {
                    format!("{}/{path}", config.canonical_base(&default.language.slug))
                } else {
                    loc
                };
                sitemap.push_str(&format!(
                    "<xhtml:link rel=\"alternate\" hreflang=\"x-default\" href=\"{}\"/>",
                    esc(&x_default)
                ));
            }
            sitemap.push_str("</url>");
        }
    }
    sitemap.push_str("</urlset>");
    output.write("sitemap.xml", sitemap)?;
    output.write(
        "robots.txt",
        format!(
            "User-agent: *\nAllow: /\nSitemap: {}/sitemap.xml\n",
            config.base_url.trim_end_matches('/')
        ),
    )?;
    output.write(".nojekyll", "")?;
    Ok(())
}
