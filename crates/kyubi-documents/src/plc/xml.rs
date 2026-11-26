//! XML exports through their profile: the shared bounded XML reader (kyubi-names) builds the
//! tree; the profile says which elements are program units, declarations, code, variables,
//! enumerations, networks, rungs and HMI widgets. Each element's line comes from one linear scan
//! of the raw text: the n-th start tag in the file is the n-th element of the tree.
use super::{Out, Profile, st};
use crate::{Refused, Settings, Sure, refused};
use kyubi_names::xml::Node;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroUsize;

fn n(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap_or(NonZeroUsize::MIN)
}

/// Byte offset and line of every start tag, in file order (CDATA, comments and declarations
/// skipped).
fn start_tags(raw: &str) -> Vec<(usize, u32)> {
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut line = 1u32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                line = line.saturating_add(1);
                i += 1;
            }
            b'<' => {
                let rest = &raw[i..];
                let skip = if rest.starts_with("<![CDATA[") {
                    rest.find("]]>").map(|e| e + 3)
                } else if rest.starts_with("<!--") {
                    rest.find("-->").map(|e| e + 3)
                } else if rest.starts_with("<?") || rest.starts_with("<!") {
                    rest.find('>').map(|e| e + 1)
                } else if rest.starts_with("</") {
                    Some(2)
                } else {
                    out.push((i, line));
                    Some(1)
                };
                let step = skip.unwrap_or(rest.len());
                line = line.saturating_add(
                    u32::try_from(rest[..step].matches('\n').count()).unwrap_or(u32::MAX),
                );
                i += step;
            }
            _ => i += 1,
        }
    }
    out
}

/// The tree walk's state.
struct Walk<'a, 'w> {
    profile: &'a Profile,
    raw: &'a str,
    tags: Vec<(usize, u32)>,
    next: usize,
    out: &'a mut Out<'w>,
}

/// The line where `text`'s first non-blank character is, searching from `from` in the raw file;
/// else `fallback`.
fn content_line(raw: &str, from: usize, text: &str, fallback: u32, tag_line: u32) -> u32 {
    let first = text.trim_start().lines().next().unwrap_or("").trim_end();
    let probe: String = first.chars().take(40).collect();
    if probe.is_empty() {
        return fallback;
    }
    let escaped = probe
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let rest = raw.get(from..).unwrap_or("");
    let at = rest
        .find(probe.as_str())
        .or_else(|| rest.find(escaped.as_str()));
    at.map_or(fallback, |at| {
        tag_line.saturating_add(u32::try_from(rest[..at].matches('\n').count()).unwrap_or(u32::MAX))
    })
}

fn descendants<'n>(node: &'n Node, local: &str, out: &mut Vec<&'n Node>) {
    for child in &node.children {
        if child.local() == local {
            out.push(child);
        }
        descendants(child, local, out);
    }
}

fn first_descendant<'n>(node: &'n Node, local: &str) -> Option<&'n Node> {
    let mut found = Vec::new();
    descendants(node, local, &mut found);
    found.into_iter().next()
}

/// Read an XML export.
pub(super) fn read(
    profile: &Profile,
    raw: &str,
    settings: &Settings,
    out: &mut Out<'_>,
) -> Result<(), Refused> {
    let limits = kyubi_names::Limits {
        document_bytes: n(settings.document_bytes),
        rows: n(settings.findings),
        xml_depth: n(settings.xml_depth),
        xml_nodes: n(settings.xml_nodes),
        runtime_threads: NonZeroUsize::MIN,
    };
    let root = kyubi_names::xml::document(raw, limits)
        .map_err(|e| refused(format!("not a readable {} export: {e:?}", profile.name)))?;
    // Function-block types first: an instance may come before its type in the file.
    let mut blocks = BTreeSet::new();
    if let Some(fb) = &profile.fb_types {
        let mut found = Vec::new();
        descendants(&root, &fb.element, &mut found);
        if root.local() == fb.element {
            found.push(&root);
        }
        for node in found {
            let wanted = match (&fb.when_attr, &fb.when) {
                (Some(attr), Some(value)) => node.attr(attr) == Some(value.as_str()),
                _ => true,
            };
            if wanted && let Some(name) = node.attr(&fb.name) {
                blocks.insert(name.to_ascii_uppercase());
            }
        }
    }
    for local in profile.declarations.iter().chain(&profile.code) {
        let mut found = Vec::new();
        descendants(&root, local, &mut found);
        for node in found {
            blocks.extend(st::declared_blocks(&node.text));
        }
    }
    out.fb_types = blocks;
    let mut walk = Walk {
        profile,
        raw,
        tags: start_tags(raw),
        next: 0,
        out,
    };
    walk.node(&root, "", None)
}

impl Walk<'_, '_> {
    fn node(&mut self, node: &Node, unit: &str, parent: Option<&Node>) -> Result<(), Refused> {
        let (offset, line) = self.tags.get(self.next).copied().unwrap_or((0, 0));
        self.next += 1;
        let local = node.local();
        let profile = self.profile;
        let mut unit = unit.to_owned();
        let is_unit = profile.units.iter().any(|u| u == local || u == &node.name);
        if is_unit
            && let Some(key) = &profile.unit_name
            && let Some(name) = node.attr(key).or_else(|| {
                first_descendant(node, key)
                    .map(|n| n.text.trim())
                    .filter(|t| !t.is_empty())
            })
        {
            unit = name.to_owned();
        }
        if profile
            .declarations
            .iter()
            .chain(&profile.code)
            .any(|c| c == local)
        {
            let first = content_line(self.raw, offset, &node.text, line, line);
            st::read(node.text.trim_start(), first, &unit, self.out)?;
            // Children are the text's wrappers (xhtml:p): count them, read nothing twice.
            self.skip(node);
            return Ok(());
        }
        if let Some(lines) = &profile.code_lines
            && local == lines.container
        {
            let mut texts = Vec::new();
            for child in node.children.iter().filter(|c| c.local() == lines.line) {
                texts.push(child.text.as_str());
            }
            let first = self.tags.get(self.next).map_or(line, |t| t.1);
            st::read(&texts.join("\n"), first, &unit, self.out)?;
            self.skip(node);
            return Ok(());
        }
        for vars in [&profile.variables, &profile.tags].into_iter().flatten() {
            if local == vars.element {
                self.variable(node, vars, parent, line, &unit)?;
            }
        }
        if let Some(enums) = &profile.enums
            && local == enums.element
        {
            self.enumeration(node, enums, line, &unit)?;
        }
        if let Some(rungs) = &profile.rungs
            && local == rungs.element
            && let Some(text) = first_descendant(node, &rungs.text)
        {
            self.rung(&text.text, rungs, line, &unit)?;
        }
        if let Some(hmi) = &profile.hmi {
            self.widget(node, hmi, line, &unit)?;
        }
        let mut starts = Vec::with_capacity(node.children.len());
        for child in &node.children {
            starts.push(self.next);
            self.node(child, &unit, Some(node))?;
        }
        // A network is the elements one container holds (an LD or FBD body, an action's body).
        if let Some(graph) = &profile.graph
            && node.children.iter().any(|c| c.attr(&graph.id).is_some())
        {
            self.graph(node, graph, &starts, &unit)?;
        }
        Ok(())
    }

    /// Count a subtree's start tags without reading it.
    fn skip(&mut self, node: &Node) {
        fn count(node: &Node) -> usize {
            node.children.iter().map(|c| 1 + count(c)).sum()
        }
        self.next += count(node);
    }

    fn variable(
        &mut self,
        node: &Node,
        vars: &super::Variables,
        parent: Option<&Node>,
        line: u32,
        unit: &str,
    ) -> Result<(), Refused> {
        let Some(name) = node
            .attr(&vars.name)
            .map(str::to_owned)
            .or_else(|| first_descendant(node, &vars.name).map(|n| n.text.trim().to_owned()))
            .filter(|n| !n.is_empty())
        else {
            return Ok(());
        };
        let ty = vars
            .type_attr
            .as_ref()
            .and_then(|a| node.attr(a).map(str::to_owned))
            .or_else(|| {
                let child = vars
                    .type_child
                    .as_ref()
                    .and_then(|c| first_descendant(node, c))?;
                Some(match child.children.first() {
                    Some(inner) if inner.local() == "derived" => {
                        inner.attr("name").unwrap_or("").to_owned()
                    }
                    Some(inner) => inner.local().to_owned(),
                    None => child.text.trim().to_owned(),
                })
            })
            .unwrap_or_default();
        let address = vars
            .address_attr
            .as_ref()
            .and_then(|a| node.attr(a).map(str::to_owned))
            .or_else(|| {
                vars.address_child
                    .as_ref()
                    .and_then(|c| first_descendant(node, c))
                    .map(|n| n.text.trim().to_owned())
            });
        let comment = vars
            .comment_child
            .as_ref()
            .and_then(|c| {
                node.children
                    .iter()
                    .find(|n| n.local() == c || n.attr("CompositionName") == Some(c.as_str()))
                    .or_else(|| first_descendant(node, c))
            })
            .map(|n| n.text.trim().to_owned())
            .unwrap_or_default();
        let init = first_descendant(node, "simpleValue").and_then(|v| v.attr("value"));
        let constant = vars
            .constant_parent_attr
            .as_ref()
            .is_some_and(|a| parent.and_then(|p| p.attr(a)) == Some("true"));
        self.out.symbol(
            &name,
            &ty,
            address.as_deref(),
            &comment,
            init,
            constant,
            line,
            unit,
        )
    }

    fn enumeration(
        &mut self,
        node: &Node,
        enums: &super::Enums,
        line: u32,
        unit: &str,
    ) -> Result<(), Refused> {
        let Some(name) = node.attr(&enums.name) else {
            return Ok(());
        };
        let mut values = Vec::new();
        descendants(node, &enums.value, &mut values);
        let mut next = 0i64;
        for value in values {
            let Some(item) = value.attr(&enums.value_name) else {
                continue;
            };
            let number = value
                .attr(&enums.value_number)
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(next);
            self.out.push(
                "meaning",
                name,
                &format!("{number} = {item}"),
                line,
                unit,
                Sure::High,
            )?;
            next = number.saturating_add(1);
        }
        Ok(())
    }

    /// `XIC(A)XIO(B)OTE(C);`: C depends on A and NOT B.
    fn rung(
        &mut self,
        text: &str,
        rungs: &super::Rungs,
        line: u32,
        unit: &str,
    ) -> Result<(), Refused> {
        for part in text.split(';') {
            let mut inputs = Vec::new();
            let mut outputs = Vec::new();
            let mut rest = part;
            while let Some(open) = rest.find('(') {
                let word = rest[..open]
                    .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("");
                let Some(close) = rest[open..].find(')') else {
                    break;
                };
                let arg = rest[open + 1..open + close].trim();
                if rungs.open.iter().any(|w| w == word) {
                    inputs.push(arg.to_owned());
                } else if rungs.closed.iter().any(|w| w == word) {
                    inputs.push(format!("NOT {arg}"));
                } else if rungs.outputs.iter().any(|w| w == word) {
                    outputs.push((word.to_owned(), arg.to_owned()));
                }
                rest = &rest[open + close + 1..];
            }
            for (instruction, target) in outputs {
                if inputs.is_empty() {
                    continue;
                }
                self.out.push(
                    "relationship",
                    &target,
                    &format!("{instruction} depends on {}", inputs.join(", ")),
                    line,
                    unit,
                    Sure::Medium,
                )?;
            }
        }
        Ok(())
    }

    fn widget(
        &mut self,
        node: &Node,
        hmi: &super::Hmi,
        line: u32,
        unit: &str,
    ) -> Result<(), Refused> {
        let Some(label) = node.attr(&hmi.label) else {
            return Ok(());
        };
        let Ok(pattern) = regex::Regex::new(&hmi.widget) else {
            return Ok(());
        };
        let Some(found) = pattern.captures(label) else {
            return Ok(());
        };
        let (kind, path) = (&found[1], &found[2]);
        let variable = path.rsplit('/').next().unwrap_or(path);
        if !hmi.states.iter().any(|s| s == kind) {
            return self.out.push(
                "hmi",
                variable,
                &format!("shown by an HMI {kind}"),
                line,
                unit,
                Sure::High,
            );
        }
        let states: Vec<&str> = node
            .children
            .iter()
            .filter_map(|c| c.attr(&hmi.label))
            .filter(|l| !l.trim().is_empty())
            .collect();
        if states.is_empty() {
            return Ok(());
        }
        self.out.push(
            "meaning",
            variable,
            &format!("HMI {kind} states: {}", states.join(", ")),
            line,
            unit,
            Sure::Medium,
        )
    }

    /// A network: each output (coil, out-variable) depends on the leaves (contacts,
    /// in-variables) upstream of it, through the blocks between.
    fn graph(
        &mut self,
        container: &Node,
        graph: &super::Graph,
        starts: &[usize],
        unit: &str,
    ) -> Result<(), Refused> {
        struct Element {
            local: String,
            name: String,
            negated: bool,
            block: Option<String>,
            upstream: Vec<String>,
            storage: Option<String>,
            index: usize,
        }
        let mut elements: BTreeMap<String, Element> = BTreeMap::new();
        for (node, &here) in container.children.iter().zip(starts) {
            if let Some(id) = node.attr(&graph.id) {
                let name = node
                    .children
                    .iter()
                    .find(|c| graph.names.iter().any(|n| n == c.local()))
                    .map(|c| c.text.trim().to_owned())
                    .unwrap_or_default();
                let mut refs = Vec::new();
                let mut inner: Vec<&Node> = node.children.iter().collect();
                while let Some(c) = inner.pop() {
                    if let Some(r) = c.attr(&graph.reference) {
                        refs.push(r.to_owned());
                    }
                    inner.extend(c.children.iter());
                }
                let local = node.local();
                elements.insert(
                    id.to_owned(),
                    Element {
                        local: local.to_owned(),
                        name,
                        negated: node.attr(&graph.negated) == Some("true"),
                        block: graph
                            .blocks
                            .iter()
                            .any(|b| b == local)
                            .then(|| node.attr(&graph.block_type).unwrap_or("").to_owned()),
                        upstream: refs,
                        storage: node.attr("storage").map(str::to_owned),
                        index: here,
                    },
                );
            }
        }
        for element in elements.values() {
            if !graph.outputs.iter().any(|o| o == &element.local) || element.name.is_empty() {
                continue;
            }
            let mut leaves = Vec::new();
            let mut through = Vec::new();
            let mut seen = BTreeSet::new();
            let mut queue: VecDeque<&String> = element.upstream.iter().collect();
            while let Some(id) = queue.pop_front() {
                if !seen.insert(id.clone()) {
                    continue;
                }
                let Some(up) = elements.get(id) else { continue };
                if graph.leaves.iter().any(|l| l == &up.local) {
                    let name = up.name.as_str();
                    if !name.is_empty() && !name.contains('#') && st::operand(name) {
                        let said = if up.negated {
                            format!("NOT {name}")
                        } else {
                            name.to_owned()
                        };
                        if !leaves.contains(&said) {
                            leaves.push(said);
                        }
                    }
                }
                if let Some(block) = &up.block
                    && !block.is_empty()
                    && !through.contains(block)
                {
                    through.push(block.clone());
                }
                queue.extend(up.upstream.iter());
            }
            if leaves.is_empty() {
                continue;
            }
            let verb = match element.storage.as_deref() {
                Some("set") => "set by",
                Some("reset") => "reset by",
                _ => "depends on",
            };
            let mut said = format!("{verb} {}", leaves.join(", "));
            if !through.is_empty() {
                said.push_str(&format!(" (through {})", through.join(", ")));
            }
            let line = self.tags.get(element.index).map_or(0, |t| t.1);
            self.out.push(
                "relationship",
                &element.name,
                &said,
                line,
                unit,
                Sure::Medium,
            )?;
        }
        Ok(())
    }
}
