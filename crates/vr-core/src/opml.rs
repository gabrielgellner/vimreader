//! Subscriptions exported from another reader, as OPML: every `outline` with an `xmlUrl`,
//! whatever folder it sits in.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outline {
    pub feed_url: String,
    pub title: Option<String>,
    pub site_url: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("not an OPML file: {0}")]
pub struct OpmlError(#[from] roxmltree::Error);

pub fn parse(text: &str) -> Result<Vec<Outline>, OpmlError> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let tree = roxmltree::Document::parse_with_options(text, options)?;
    let mut seen = std::collections::HashSet::new();
    let attr = |node: roxmltree::Node, name: &str| {
        node.attribute(name)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Ok(tree
        .descendants()
        .filter(|node| node.has_tag_name("outline"))
        .filter_map(|node| {
            let feed_url = attr(node, "xmlUrl")?;
            seen.insert(feed_url.clone()).then(|| Outline {
                feed_url,
                title: attr(node, "title").or_else(|| attr(node, "text")),
                site_url: attr(node, "htmlUrl"),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_outlines_once_each() {
        let text = r#"<?xml version="1.0"?>
            <opml version="2.0"><body>
              <outline text="Blogs">
                <outline text="A" xmlUrl="https://a.example/feed" htmlUrl="https://a.example"/>
                <outline title="B title" text="B" xmlUrl="https://b.example/rss"/>
              </outline>
              <outline text="A again" xmlUrl="https://a.example/feed"/>
            </body></opml>"#;
        let outlines = parse(text).unwrap();
        assert_eq!(outlines.len(), 2);
        assert_eq!(outlines[0].title.as_deref(), Some("A"));
        assert_eq!(outlines[0].site_url.as_deref(), Some("https://a.example"));
        assert_eq!(outlines[1].title.as_deref(), Some("B title"));
    }
}
