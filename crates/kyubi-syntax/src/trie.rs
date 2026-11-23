//! The model's real names in a trie: completion of a prefix (shortest first, then in order) and
//! names within an edit distance, each search counting the nodes it visits and stopping at the
//! settings' bound. Walking to a prefix costs its length; nothing scans every name.
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone)]
struct Node {
    children: BTreeMap<char, usize>,
    end: bool,
    /// What the name is, when the model says (shown beside a suggestion).
    label: Option<String>,
}

/// Names held for completion and checking.
#[derive(Debug, Clone)]
pub struct Trie {
    nodes: Vec<Node>,
    len: usize,
}

impl Default for Trie {
    fn default() -> Self {
        Self {
            nodes: vec![Node::default()],
            len: 0,
        }
    }
}

/// What a search found and the nodes it visited.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    /// Names, ranked.
    pub names: Vec<String>,
    /// Each name's label, in the same order.
    pub labels: Vec<Option<String>>,
    /// Nodes visited.
    pub visited: usize,
    /// Whether the search stopped at its bound before looking everywhere.
    pub cut: bool,
}

impl Trie {
    /// Names from `names`, at most `most` of them, each at most `chars` characters (longer
    /// names and those past `most` are left out and counted).
    pub fn new<'a>(
        names: impl IntoIterator<Item = &'a str>,
        most: usize,
        chars: usize,
    ) -> (Self, usize) {
        Self::labelled(names.into_iter().map(|n| (n, None)), most, chars)
    }

    /// Names with their labels, as [`Trie::new`].
    pub fn labelled<'a>(
        names: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
        most: usize,
        chars: usize,
    ) -> (Self, usize) {
        let mut trie = Self::default();
        let mut left_out = 0;
        for (name, label) in names {
            if trie.len >= most || name.is_empty() || name.chars().count() > chars {
                left_out += 1;
                continue;
            }
            trie.insert(name, label);
        }
        (trie, left_out)
    }

    fn insert(&mut self, name: &str, label: Option<&str>) {
        let mut at = 0;
        for c in name.chars() {
            at = match self.nodes[at].children.get(&c) {
                Some(&next) => next,
                None => {
                    self.nodes.push(Node::default());
                    let next = self.nodes.len() - 1;
                    self.nodes[at].children.insert(c, next);
                    next
                }
            };
        }
        if !self.nodes[at].end {
            self.nodes[at].end = true;
            self.nodes[at].label = label.map(str::to_owned);
            self.len += 1;
        }
    }

    /// How many names it holds.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn walk(&self, prefix: &str) -> Option<usize> {
        let mut at = 0;
        for c in prefix.chars() {
            at = *self.nodes[at].children.get(&c)?;
        }
        Some(at)
    }

    /// The label of a held name.
    pub fn label(&self, name: &str) -> Option<&str> {
        self.walk(name)
            .and_then(|at| self.nodes[at].label.as_deref())
    }

    /// Whether `name` is held (costs its length).
    pub fn contains(&self, name: &str) -> bool {
        self.walk(name).is_some_and(|at| self.nodes[at].end)
    }

    /// Up to `most` names starting with `prefix`, in order (a name before the longer names it
    /// begins), visiting at most `budget` nodes past the prefix: depth first, so `most` names
    /// cost about `most` times their length, however many names the trie holds.
    pub fn complete(&self, prefix: &str, most: usize, budget: usize) -> Found {
        let mut found = Found {
            visited: prefix.chars().count(),
            ..Found::default()
        };
        let Some(start) = self.walk(prefix) else {
            return found;
        };
        let mut spent = 0;
        let mut stack = vec![(start, prefix.to_owned())];
        while let Some((at, text)) = stack.pop() {
            if found.names.len() >= most {
                break;
            }
            if spent >= budget {
                found.cut = true;
                break;
            }
            spent += 1;
            let node = &self.nodes[at];
            if node.end {
                found.names.push(text.clone());
                found.labels.push(node.label.clone());
            }
            for (c, &next) in node.children.iter().rev() {
                let mut longer = text.clone();
                longer.push(*c);
                stack.push((next, longer));
            }
        }
        found.visited += spent;
        found
    }

    /// Up to `most` names within `distance` edits of `word` (closest first, then in order),
    /// visiting at most `budget` nodes.
    pub fn near(&self, word: &str, distance: usize, most: usize, budget: usize) -> Found {
        let word: Vec<char> = word.chars().collect();
        let first: Vec<usize> = (0..=word.len()).collect();
        let mut found = Found::default();
        let mut hits: Vec<(usize, String)> = Vec::new();
        // Depth first; each frame: node, its text, the edit-distance row reaching it.
        let mut stack = vec![(0_usize, String::new(), first)];
        while let Some((at, text, row)) = stack.pop() {
            if found.visited >= budget {
                found.cut = true;
                break;
            }
            found.visited += 1;
            let node = &self.nodes[at];
            if node.end && row[word.len()] <= distance && !text.is_empty() {
                hits.push((row[word.len()], text.clone()));
            }
            if row.iter().min().is_some_and(|&m| m > distance) {
                continue;
            }
            for (c, &next) in node.children.iter().rev() {
                let mut below = Vec::with_capacity(row.len());
                below.push(row[0] + 1);
                for i in 1..=word.len() {
                    let swap = row[i - 1] + usize::from(word[i - 1] != *c);
                    below.push(swap.min(row[i] + 1).min(below[i - 1] + 1));
                }
                let mut longer = text.clone();
                longer.push(*c);
                stack.push((next, longer, below));
            }
        }
        hits.sort();
        found.names = hits.into_iter().take(most).map(|(_, name)| name).collect();
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_is_shortest_first_and_near_finds_one_edit_away() {
        let (trie, left_out) = Trie::new(
            [
                "TIC-101",
                "TI-1",
                "TIC-1010",
                "PI-7",
                "x".repeat(9).as_str(),
            ],
            10,
            8,
        );
        assert_eq!(left_out, 1);
        assert_eq!(
            trie.complete("TI", 10, 100).names,
            ["TI-1", "TIC-101", "TIC-1010"]
        );
        assert!(trie.complete("ZZ", 10, 100).names.is_empty());
        assert_eq!(trie.near("TIC-10l", 1, 10, 1000).names, ["TIC-101"]);
        assert_eq!(trie.near("TIC-101", 0, 10, 1000).names, ["TIC-101"]);
        let cut = trie.complete("", 10, 2);
        assert!(cut.cut && cut.visited <= 2);
    }
}
