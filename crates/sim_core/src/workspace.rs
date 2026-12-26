//! Model variables ("model workspace") used by parameter expressions (#94, DES-02 §variables).
//!
//! A model stores its variables as `name → expression` strings (`Model::variables`).
//! [`Workspace::from_definitions`] evaluates them into numeric [`Value`]s; parameter
//! expressions are then evaluated with [`crate::expr::parse_value_in`].
//!
//! Definitions are evaluated in dependency order; cycles, unknown identifiers and
//! dependencies on broken variables are reported per variable (#155, DES-07 §1.3).
use crate::expr::{identifiers_with_known_variables, parse_value_in, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Names that cannot be used as variables (built-in constants of the expression language).
pub const RESERVED_NAMES: &[&str] = &["pi", "inf", "Inf", "eps", "NaN", "nan", "true", "false"];

/// Evaluated variables, looked up by name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Workspace {
    values: BTreeMap<String, Value>,
}

/// Why a variable definition could not be evaluated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("variable '{name}': {message}")]
pub struct VariableError {
    /// Variable name as written in `Model::variables`.
    pub name: String,
    /// Human-readable reason (English, lower-case first letter).
    pub message: String,
}

// Diagnostic labels are repeated across dependent errors. Bound their rendered
// size independently of the original identifier stored in VariableError::name.
const MAX_DIAGNOSTIC_NAME_BYTES: usize = 20;
fn diagnostic_name(name: &str) -> String {
    if name.len() <= MAX_DIAGNOSTIC_NAME_BYTES {
        name.to_owned()
    } else {
        // Valid workspace names are ASCII. This also handles arbitrary Unicode
        // safely should this helper gain a caller with an unvalidated name.
        let mut end = MAX_DIAGNOSTIC_NAME_BYTES - '…'.len_utf8();
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &name[..end])
    }
}

impl Workspace {
    /// Empty workspace.
    pub fn new() -> Workspace {
        Workspace::default()
    }

    /// Value of a variable. `name` may contain dots for struct fields (`az.Umax`).
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    /// Inserts or replaces a variable.
    pub fn insert(&mut self, name: &str, value: Value) {
        self.values.insert(name.to_string(), value);
    }

    /// Variable names in sorted order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    /// True if there are no variables.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Evaluates `Model::variables`.
    ///
    /// Definitions may reference each other in any order; they are evaluated in
    /// dependency order (ties by name). Invalid names, expression errors, cycles and
    /// dependencies on a broken variable are reported per variable, sorted by name.
    pub fn from_definitions(
        defs: &BTreeMap<String, String>,
    ) -> Result<Workspace, Vec<VariableError>> {
        let mut errors: BTreeMap<String, String> = BTreeMap::new();
        // name -> variables it depends on (only names defined in `defs`).
        let mut deps: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (name, expr) in defs {
            if !is_valid_variable_name(name) {
                errors.insert(name.clone(), "invalid variable name".into());
                continue;
            }
            match identifiers_with_known_variables(expr, |n| defs.contains_key(n)) {
                Ok(ids) => {
                    let d = ids
                        .iter()
                        .filter_map(|i| defs.get_key_value(i).map(|(k, _)| k.as_str()))
                        .filter(|k| is_valid_variable_name(k))
                        .collect();
                    deps.insert(name.as_str(), d);
                }
                Err(e) => {
                    errors.insert(name.clone(), e.to_string());
                }
            }
        }
        // Kahn's algorithm over the valid, lexable definitions.
        let mut indeg: BTreeMap<&str, usize> = BTreeMap::new();
        let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (n, d) in &deps {
            let known: Vec<&str> = d.iter().copied().filter(|x| deps.contains_key(x)).collect();
            indeg.insert(n, known.len());
            for x in known {
                users.entry(x).or_default().push(n);
            }
        }
        let mut ready: BTreeSet<&str> = indeg
            .iter()
            .filter(|(_, d)| **d == 0)
            .map(|(n, _)| *n)
            .collect();
        let mut ws = Workspace::new();
        let mut done: BTreeSet<&str> = BTreeSet::new();
        while let Some(n) = ready.pop_first() {
            done.insert(n);
            let d = deps.get(n).cloned().unwrap_or_default();
            if let Some(bad) = d.iter().find(|x| errors.contains_key(**x)) {
                errors.insert(
                    n.to_string(),
                    format!("depends on an invalid variable '{}'", diagnostic_name(bad)),
                );
            } else if let Some(expr) = defs.get(n) {
                match parse_value_in(expr, &ws) {
                    Ok(v) => ws.insert(n, v),
                    Err(e) => {
                        errors.insert(n.to_string(), e.to_string());
                    }
                }
            }
            for u in users.get(n).cloned().unwrap_or_default() {
                if let Some(k) = indeg.get_mut(u) {
                    *k = k.saturating_sub(1);
                    if *k == 0 {
                        ready.insert(u);
                    }
                }
            }
        }
        // Remaining variables are on a cycle or depend on one.
        let rest: BTreeSet<&str> = deps.keys().copied().filter(|n| !done.contains(n)).collect();
        let edges = |n: &str| -> Vec<&str> {
            deps.get(n)
                .map(|d| d.iter().copied().filter(|x| rest.contains(x)).collect())
                .unwrap_or_default()
        };
        // Iterative Kosaraju: visit each remaining dependency edge only
        // in its forward/reverse passes, rather than searching from every pair.
        let mut seen = BTreeSet::new();
        let mut finish = Vec::new();
        for &start in &rest {
            let mut stack = vec![(start, false)];
            while let Some((n, expanded)) = stack.pop() {
                if expanded {
                    finish.push(n);
                } else if seen.insert(n) {
                    stack.push((n, true));
                    stack.extend(edges(n).into_iter().rev().map(|next| (next, false)));
                }
            }
        }
        let mut seen = BTreeSet::new();
        let mut on_cycle = BTreeSet::new();
        for start in finish.into_iter().rev() {
            if !seen.insert(start) {
                continue;
            }
            let mut component = BTreeSet::new();
            let mut stack = vec![start];
            while let Some(n) = stack.pop() {
                component.insert(n);
                for &next in users.get(n).into_iter().flatten() {
                    if rest.contains(next) && seen.insert(next) {
                        stack.push(next);
                    }
                }
            }
            let start = *component.first().expect("nonempty component");
            if component.len() == 1 && !edges(start).contains(&start) {
                continue;
            }
            // Reverse BFS from the smallest member gives a deterministic route
            // back to it, including when a different member has a self-loop.
            let mut next_to_start = BTreeMap::new();
            next_to_start.insert(start, start);
            let mut queue = VecDeque::from([start]);
            while let Some(n) = queue.pop_front() {
                for &previous in users.get(n).into_iter().flatten() {
                    if component.contains(previous) && !next_to_start.contains_key(previous) {
                        next_to_start.insert(previous, n);
                        queue.push_back(previous);
                    }
                }
            }
            let first = edges(start)
                .into_iter()
                .find(|n| component.contains(n) && (*n != start || component.len() == 1))
                .expect("cyclic component has an internal edge");
            let mut path = vec![start];
            let mut cur = first;
            while cur != start {
                path.push(cur);
                cur = next_to_start[cur];
            }
            path.push(start);
            // A full witness copied into every error would itself require
            // quadratic memory for a long ring. Keep small diagnostics exact.
            const MAX_PATH_NAMES: usize = 16;
            let mut names_abbreviated = false;
            let mut display = |name: &str| {
                names_abbreviated |= name.len() > MAX_DIAGNOSTIC_NAME_BYTES;
                diagnostic_name(name)
            };
            let path_abbreviated = path.len() > MAX_PATH_NAMES;
            let rendered = if path_abbreviated {
                let prefix = path[..MAX_PATH_NAMES - 1]
                    .iter()
                    .map(|n| display(n))
                    .collect::<Vec<_>>()
                    .join(" -> ");
                format!("{prefix} -> ... -> {}", display(start))
            } else {
                path.iter()
                    .map(|n| display(n))
                    .collect::<Vec<_>>()
                    .join(" -> ")
            };
            let message = if path_abbreviated || names_abbreviated {
                format!(
                    "cyclic definition ({rendered}; {} edges{})",
                    path.len() - 1,
                    if names_abbreviated {
                        ", names abbreviated"
                    } else {
                        ""
                    }
                )
            } else {
                format!("cyclic definition ({rendered})")
            };
            for n in component {
                on_cycle.insert(n);
                errors.insert(n.to_string(), message.clone());
            }
        }
        for n in rest.iter().filter(|n| !on_cycle.contains(*n)) {
            let bad = deps
                .get(n)
                .and_then(|d| {
                    d.iter()
                        .find(|x| errors.contains_key(**x) || rest.contains(*x))
                        .copied()
                })
                .unwrap_or(n);
            errors.insert(
                n.to_string(),
                format!("depends on an invalid variable '{}'", diagnostic_name(bad)),
            );
        }
        if errors.is_empty() {
            Ok(ws)
        } else {
            Err(errors
                .into_iter()
                .map(|(name, message)| VariableError { name, message })
                .collect())
        }
    }
}

/// Result of reading assignments from a MATLAB script.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MImport {
    /// `(name, expr)` in order of appearance; a name assigned twice keeps the last
    /// expression at the position of its last assignment.
    pub assignments: Vec<(String, String)>,
    /// `(1-based line number, trimmed line)` of lines that were not understood.
    pub skipped: Vec<(usize, String)>,
}

const BLOCK_KEYWORDS: &[&str] = &["if", "for", "while", "switch", "try", "function", "parfor"];

/// Splits `line` at `;` and `,` outside brackets and parentheses.
fn split_statements(line: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in line.char_indices() {
        match c {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth -= 1,
            ';' | ',' if depth <= 0 => {
                out.push(&line[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&line[start..]);
    out
}

/// `NAME = EXPR` with a valid variable name; the first `=` that is not part of
/// `==`, `~=`, `<=` or `>=`.
fn assignment(stmt: &str) -> Option<(String, String)> {
    let b = stmt.as_bytes();
    let pos = (0..b.len()).find(|&i| {
        b[i] == b'='
            && b.get(i + 1) != Some(&b'=')
            && !(i > 0 && matches!(b[i - 1], b'=' | b'~' | b'<' | b'>'))
    })?;
    let name = stmt[..pos].trim();
    let expr = stmt[pos + 1..].trim();
    (is_valid_variable_name(name) && !expr.is_empty()).then(|| (name.to_string(), expr.to_string()))
}

/// Reads plain `NAME = EXPR` assignments from a MATLAB script (#158).
///
/// Only top-level assignments are taken; control flow blocks, line continuations,
/// lines that mix quotes with comments and any other statement are reported in
/// `skipped`. MATLAB block comments are ignored. No MATLAB code is run.
pub fn parse_m_assignments(src: &str) -> MImport {
    let mut out = MImport::default();
    let mut depth = 0usize;
    let mut comment_depth = 0usize;
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    for (n, raw) in src.lines().enumerate() {
        let lineno = n + 1;
        let trimmed = raw.trim();
        // MATLAB block comment delimiters must occupy their own lines. Ignore
        // even nested comments before examining assignments or control flow.
        if trimmed == "%{" {
            comment_depth += 1;
            continue;
        }
        if trimmed == "%}" && comment_depth > 0 {
            comment_depth -= 1;
            continue;
        }
        if comment_depth > 0 || trimmed.is_empty() {
            continue;
        }
        let first_word: String = trimmed
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let is_end = trimmed == "end" || trimmed == "end;";
        if BLOCK_KEYWORDS.contains(&first_word.as_str()) {
            depth += 1;
            out.skipped.push((lineno, trimmed.to_string()));
            continue;
        }
        if is_end {
            depth = depth.saturating_sub(1);
            out.skipped.push((lineno, trimmed.to_string()));
            continue;
        }
        if depth > 0 {
            out.skipped.push((lineno, trimmed.to_string()));
            continue;
        }
        let has_quote = trimmed.contains('\'');
        if trimmed.contains("...") || (has_quote && trimmed.contains('%')) {
            out.skipped.push((lineno, trimmed.to_string()));
            continue;
        }
        let code = match trimmed.find('%') {
            Some(i) => trimmed[..i].trim(),
            None => trimmed,
        };
        if code.is_empty() {
            continue; // comment-only line
        }
        let mut other = false;
        for stmt in split_statements(code) {
            if stmt.trim().is_empty() {
                continue;
            }
            match assignment(stmt) {
                Some((name, expr)) => {
                    out.assignments.retain(|(k, _)| *k != name);
                    out.assignments.push((name, expr));
                }
                None => other = true,
            }
        }
        if other {
            out.skipped.push((lineno, trimmed.to_string()));
        }
    }
    out
}

/// True for `[A-Za-z][A-Za-z0-9_]*` segments joined by `.` (struct fields), not reserved.
pub fn is_valid_variable_name(name: &str) -> bool {
    if RESERVED_NAMES.contains(&name) {
        return false;
    }
    !name.is_empty()
        && name.split('.').all(|seg| {
            let mut c = seg.chars();
            matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic())
                && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(is_valid_variable_name("Kp"));
        assert!(is_valid_variable_name("az.Umax"));
        assert!(is_valid_variable_name("x_1"));
        assert!(!is_valid_variable_name("1x"));
        assert!(!is_valid_variable_name("_x"));
        assert!(!is_valid_variable_name("a..b"));
        assert!(!is_valid_variable_name("pi"));
        assert!(!is_valid_variable_name(""));
    }

    #[test]
    fn empty_definitions() {
        assert_eq!(
            Workspace::from_definitions(&BTreeMap::new()),
            Ok(Workspace::new())
        );
    }

    fn defs(v: &[(&str, &str)]) -> BTreeMap<String, String> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    fn msg(e: &[VariableError], name: &str) -> String {
        e.iter()
            .find(|x| x.name == name)
            .map(|x| x.message.clone())
            .unwrap_or_default()
    }

    /// #155 §H.
    #[test]
    fn evaluation_table() {
        let ws = Workspace::from_definitions(&defs(&[("a", "b*2"), ("b", "3")])).unwrap();
        assert_eq!(ws.get("a"), Some(&Value::Scalar(6.0)));
        assert_eq!(ws.get("b"), Some(&Value::Scalar(3.0)));

        let e = Workspace::from_definitions(&defs(&[("x", "y")])).unwrap_err();
        assert_eq!(msg(&e, "x"), "unknown identifier 'y' (at byte 0)");

        let e = Workspace::from_definitions(&defs(&[("a", "b"), ("b", "a")])).unwrap_err();
        assert_eq!(e.len(), 2);
        assert_eq!(msg(&e, "a"), "cyclic definition (a -> b -> a)");
        assert_eq!(msg(&e, "b"), "cyclic definition (a -> b -> a)");

        let e = Workspace::from_definitions(&defs(&[("c", "a+1"), ("a", "b"), ("b", "a")]))
            .unwrap_err();
        assert_eq!(msg(&e, "c"), "depends on an invalid variable 'a'");

        let e = Workspace::from_definitions(&defs(&[("pi", "3")])).unwrap_err();
        assert_eq!(msg(&e, "pi"), "invalid variable name");

        let ws =
            Workspace::from_definitions(&defs(&[("az.Umax", "3/2"), ("k", "az.Umax*2")])).unwrap();
        assert_eq!(ws.get("az.Umax"), Some(&Value::Scalar(1.5)));
        assert_eq!(ws.get("k"), Some(&Value::Scalar(3.0)));

        let e = Workspace::from_definitions(&defs(&[("K", "K+1")])).unwrap_err();
        assert_eq!(msg(&e, "K"), "cyclic definition (K -> K)");

        let e = Workspace::from_definitions(&defs(&[("a", "x"), ("b", "a*2")])).unwrap_err();
        assert_eq!(msg(&e, "b"), "depends on an invalid variable 'a'");
        // Errors come sorted by name.
        assert_eq!(e[0].name, "a");
    }

    #[test]
    fn cyclic_definition_reports_a_real_closed_path() {
        let e = Workspace::from_definitions(&defs(&[
            ("a", "b"),
            ("b", "b+c"),
            ("c", "a"),
            ("dependent", "a+1"),
        ]))
        .unwrap_err();
        for name in ["a", "b", "c"] {
            assert_eq!(msg(&e, name), "cyclic definition (a -> b -> c -> a)");
        }
        assert_eq!(msg(&e, "dependent"), "depends on an invalid variable 'a'");
    }

    #[test]
    fn cycle_classification_matches_exhaustive_three_node_graphs() {
        let names = ["a", "b", "c"];
        for mask in 0u16..512 {
            let mut reach = [[false; 3]; 3];
            let mut defs = BTreeMap::new();
            for i in 0..3 {
                let mut terms = vec![];
                for j in 0..3 {
                    if mask & (1 << (i * 3 + j)) != 0 {
                        reach[i][j] = true;
                        terms.push(names[j]);
                    }
                }
                defs.insert(
                    names[i].into(),
                    if terms.is_empty() {
                        "1".into()
                    } else {
                        terms.join("+")
                    },
                );
            }
            let direct = reach;
            for k in 0..3 {
                for i in 0..3 {
                    for j in 0..3 {
                        reach[i][j] |= reach[i][k] && reach[k][j];
                    }
                }
            }
            let evaluated = Workspace::from_definitions(&defs);
            let errors = evaluated.err().unwrap_or_default();
            for i in 0..3 {
                let m = msg(&errors, names[i]);
                if reach[i][i] {
                    assert!(m.starts_with("cyclic definition ("), "mask {mask}: {m}");
                    let path: Vec<_> = m
                        .trim_start_matches("cyclic definition (")
                        .trim_end_matches(')')
                        .split(" -> ")
                        .collect();
                    assert_eq!(path.first(), path.last(), "mask {mask}: {m}");
                    for edge in path.windows(2) {
                        let src = names.iter().position(|n| *n == edge[0]).unwrap();
                        let dst = names.iter().position(|n| *n == edge[1]).unwrap();
                        assert!(direct[src][dst], "mask {mask}: {m}");
                    }
                } else if (0..3).any(|j| reach[i][j] && reach[j][j]) {
                    assert!(
                        m.starts_with("depends on an invalid variable"),
                        "mask {mask}: {m}"
                    );
                } else {
                    assert!(m.is_empty(), "mask {mask}: {m}");
                }
            }
        }
    }

    #[test]
    fn large_ring_keeps_diagnostics_bounded_and_does_not_recurse() {
        let count = 10_000;
        let definitions: BTreeMap<_, _> = (0..count)
            .map(|i| (format!("v{i:05}"), format!("v{:05}", (i + 1) % count)))
            .collect();
        let errors = Workspace::from_definitions(&definitions).unwrap_err();
        assert_eq!(errors.len(), count);
        assert!(errors.iter().all(|e| e.message.len() < 256));
        assert!(errors[0].message.ends_with("; 10000 edges)"));
    }

    #[test]
    fn large_cycle_with_long_identifier_bounds_rendered_diagnostic_bytes() {
        let count = 1_000;
        let long_name = format!("a{}", "x".repeat(100_000));
        let names: Vec<_> = std::iter::once(long_name.clone())
            .chain((1..count).map(|i| format!("v{i:05}")))
            .collect();
        let definitions: BTreeMap<_, _> = (0..count)
            .map(|i| (names[i].clone(), names[(i + 1) % count].clone()))
            .collect();
        let mut definitions = definitions;
        definitions.insert("zzdependent".into(), long_name.clone());
        let errors = Workspace::from_definitions(&definitions).unwrap_err();
        assert_eq!(errors.len(), count + 1);
        assert_eq!(errors[0].name, long_name);
        assert!(errors
            .last()
            .unwrap()
            .message
            .starts_with("depends on an invalid variable 'a"));
        assert!(errors.iter().all(|e| e.message.len() <= 512));
        assert!(errors[0]
            .message
            .ends_with("; 1000 edges, names abbreviated)"));
        assert!(errors[0].message.contains("…"));
        let two = Workspace::from_definitions(&defs(&[(&long_name, "b"), ("b", &long_name)]))
            .unwrap_err();
        assert!(two
            .iter()
            .all(|e| e.message.ends_with("; 2 edges, names abbreviated)")));
        assert!(two.iter().all(|e| e.message.len() <= 512));
    }

    /// #158 §H.
    #[test]
    fn m_script_assignments() {
        let src = "% parameters\nKp = 2;  Ki = 0.5 % integral gain\naz.Umax = 1.5;\nif x > 0\n  y = 3;\nend\nload('data.mat')\nt_skok = 1\nA = [1, 2; 3, 4];\nKp = 4;\n";
        let m = parse_m_assignments(src);
        let a: Vec<(&str, &str)> = m
            .assignments
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        assert_eq!(
            a,
            vec![
                ("Ki", "0.5"),
                ("az.Umax", "1.5"),
                ("t_skok", "1"),
                ("A", "[1, 2; 3, 4]"),
                ("Kp", "4")
            ]
        );
        let s: Vec<(usize, &str)> = m.skipped.iter().map(|(n, l)| (*n, l.as_str())).collect();
        assert_eq!(
            s,
            vec![
                (4, "if x > 0"),
                (5, "y = 3;"),
                (6, "end"),
                (7, "load('data.mat')")
            ]
        );
        let m = parse_m_assignments("a = 1 ...\n  + 2\nb = (x == 1)\nc='a' % q\n");
        assert_eq!(
            m.assignments,
            vec![("b".to_string(), "(x == 1)".to_string())]
        );
        assert_eq!(m.skipped.len(), 3);
    }

    #[test]
    fn invalid_name_reported() {
        let defs = BTreeMap::from([("1x".to_string(), "1".to_string())]);
        let e = Workspace::from_definitions(&defs).unwrap_err();
        assert_eq!(e[0].name, "1x");
    }
}
