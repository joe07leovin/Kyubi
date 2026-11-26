//! Paging as one bounded walk. The style is data; reading an item count or a cursor out of
//! an answer is the caller's (it knows the format), handed over as [`PageFacts`]. The walk
//! ends at an empty or short page, a missing cursor or no `rel="next"` link; it is refused
//! at the page budget, at a repeated position and at a next link off the endpoint.
use crate::{
    Error,
    client::{Request, Response},
};
use reqwest::Url;
use serde::Deserialize;
use std::{collections::BTreeSet, num::NonZeroUsize};

/// How the far side splits a list.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(tag = "style", rename_all = "snake_case", deny_unknown_fields)]
pub enum Paging {
    /// One answer holds everything.
    #[default]
    None,
    /// The answer holds a cursor sent back as one query parameter; none ends the walk.
    Cursor {
        /// Query parameter carrying the cursor.
        param: String,
    },
    /// Offset and limit query parameters; a short page ends the walk.
    Offset {
        /// Offset parameter.
        offset_param: String,
        /// Limit parameter.
        limit_param: String,
        /// Items asked per page.
        limit: NonZeroUsize,
        /// First offset.
        #[serde(default)]
        start: u64,
    },
    /// Page number and size query parameters; a short page ends the walk.
    Page {
        /// Page-number parameter.
        page_param: String,
        /// Page-size parameter.
        size_param: String,
        /// Items asked per page.
        size: NonZeroUsize,
        /// Number of the first page.
        #[serde(default)]
        first: u64,
    },
    /// RFC 8288 `Link` header with `rel="next"`, on the endpoint's own origin and directory.
    Link,
}

/// What the caller read from one answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageFacts {
    /// Items on this page.
    pub items: usize,
    /// Cursor for the next page (cursor paging); `None` or empty ends the walk.
    pub cursor: Option<String>,
}

/// The pager state; see [`crate::client::Client::pages`] for the async walk.
#[derive(Debug)]
pub struct Pager {
    paging: Paging,
    base: Request,
    max_pages: NonZeroUsize,
    pages: usize,
    position: u64,
    seen: BTreeSet<String>,
}
impl Pager {
    /// A walk from `base`.
    pub fn new(paging: Paging, base: Request, max_pages: NonZeroUsize) -> Self {
        Self {
            paging,
            base,
            max_pages,
            pages: 0,
            position: 0,
            seen: BTreeSet::new(),
        }
    }
    /// The first request.
    ///
    /// # Errors
    /// A page budget of zero cannot happen; an overflowing position.
    pub fn first(&mut self) -> Result<Request, Error> {
        let mut request = self.base.clone();
        match &self.paging {
            Paging::None | Paging::Cursor { .. } | Paging::Link => {}
            Paging::Offset {
                offset_param,
                limit_param,
                limit,
                start,
            } => {
                self.position = *start;
                request.set_query(offset_param, start.to_string());
                request.set_query(limit_param, limit.to_string());
            }
            Paging::Page {
                page_param,
                size_param,
                size,
                first,
            } => {
                self.position = *first;
                request.set_query(page_param, first.to_string());
                request.set_query(size_param, size.to_string());
            }
        }
        self.pages = 1;
        Ok(request)
    }
    fn budget(&mut self) -> Result<(), Error> {
        if self.pages >= self.max_pages.get() {
            return Err(Error::Budget("pages"));
        }
        self.pages += 1;
        Ok(())
    }
    fn fresh(&mut self, position: String) -> Result<(), Error> {
        if self.seen.insert(position) {
            Ok(())
        } else {
            Err(Error::Paging("the far side repeated a page position"))
        }
    }
    /// The request after `response`, or `None` when the walk is over.
    ///
    /// # Errors
    /// Page budget reached, a repeated position, a malformed `Link` header or a next link
    /// off the endpoint.
    pub fn advance(
        &mut self,
        base: &Url,
        response: &Response,
        facts: &PageFacts,
    ) -> Result<Option<Request>, Error> {
        let mut request = self.base.clone();
        match self.paging.clone() {
            Paging::None => return Ok(None),
            Paging::Cursor { param } => {
                let Some(cursor) = facts.cursor.clone().filter(|c| !c.is_empty()) else {
                    return Ok(None);
                };
                if facts.items == 0 {
                    return Ok(None);
                }
                self.fresh(cursor.clone())?;
                self.budget()?;
                request.set_query(&param, cursor);
            }
            Paging::Offset {
                offset_param,
                limit_param,
                limit,
                ..
            } => {
                if facts.items < limit.get() {
                    return Ok(None);
                }
                self.position = self
                    .position
                    .checked_add(limit.get() as u64)
                    .ok_or(Error::Paging("the offset overflows"))?;
                self.budget()?;
                request.set_query(&offset_param, self.position.to_string());
                request.set_query(&limit_param, limit.to_string());
            }
            Paging::Page {
                page_param,
                size_param,
                size,
                ..
            } => {
                if facts.items < size.get() {
                    return Ok(None);
                }
                self.position = self
                    .position
                    .checked_add(1)
                    .ok_or(Error::Paging("the page number overflows"))?;
                self.budget()?;
                request.set_query(&page_param, self.position.to_string());
                request.set_query(&size_param, size.to_string());
            }
            Paging::Link => {
                let mut next = None;
                for value in response.header_values("link") {
                    let text = std::str::from_utf8(value)
                        .map_err(|_| Error::Paging("malformed Link header"))?;
                    for (target, rels) in parse_link(text)? {
                        if rels
                            .split_ascii_whitespace()
                            .any(|r| r.eq_ignore_ascii_case("next"))
                        {
                            if next.is_some() {
                                return Err(Error::Paging("more than one next link"));
                            }
                            next = Some(target);
                        }
                    }
                }
                let Some(next) = next else {
                    return Ok(None);
                };
                let url = response
                    .url
                    .join(&next)
                    .map_err(|_| Error::Paging("malformed next link"))?;
                if url.origin() != base.origin()
                    || !url.path().starts_with(base.path())
                    || url.fragment().is_some()
                    || !url.username().is_empty()
                    || url.password().is_some()
                {
                    return Err(Error::Paging("the next link leaves the endpoint"));
                }
                self.fresh(url.as_str().to_owned())?;
                self.budget()?;
                request.link = Some(url);
            }
        }
        Ok(Some(request))
    }
}

/// Parse an RFC 8288 `Link` value into (target, rel) pairs. Strict: a link without `<...>`
/// or with an unterminated quote is refused, not guessed.
///
/// # Errors
/// [`Error::Paging`] for a malformed value.
pub fn parse_link(text: &str) -> Result<Vec<(String, String)>, Error> {
    let bad = || Error::Paging("malformed Link header");
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let after = rest.strip_prefix('<').ok_or_else(bad)?;
        let end = after.find('>').ok_or_else(bad)?;
        let target = &after[..end];
        if target.chars().any(|c| c.is_control() || c == '<') {
            return Err(bad());
        }
        rest = after[end + 1..].trim_start();
        let mut rel = String::new();
        loop {
            if let Some(next) = rest.strip_prefix(',') {
                rest = next.trim_start();
                break;
            }
            if rest.is_empty() {
                break;
            }
            let param = rest.strip_prefix(';').ok_or_else(bad)?.trim_start();
            let eq = param.find('=').ok_or_else(bad)?;
            let name = param[..eq].trim();
            let value_text = param[eq + 1..].trim_start();
            let (value, remaining) = if let Some(quoted) = value_text.strip_prefix('"') {
                let close = quoted.find('"').ok_or_else(bad)?;
                (&quoted[..close], &quoted[close + 1..])
            } else {
                let close = value_text.find([';', ',']).unwrap_or(value_text.len());
                (value_text[..close].trim(), &value_text[close..])
            };
            if name.is_empty() {
                return Err(bad());
            }
            if name.eq_ignore_ascii_case("rel") && rel.is_empty() {
                rel = value.to_owned();
            }
            rest = remaining.trim_start();
        }
        out.push((target.to_owned(), rel));
    }
    Ok(out)
}
