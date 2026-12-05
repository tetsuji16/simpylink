//! Model variables ("model workspace") used by parameter expressions (#94, DES-02 §variables).
//!
//! A model stores its variables as `name → expression` strings (`Model::variables`).
//! [`Workspace::from_definitions`] evaluates them into numeric [`Value`]s; parameter
//! expressions are then evaluated with [`crate::expr::parse_value_in`].
//!
//! Definitions are evaluated in dependency order; cycles, unknown identifiers and
//! dependencies on broken variables are reported per variable (#155, DES-07 §1.3).
use crate::expr::{identifiers, parse_value_in, Value};
use std::collections::{BTreeMap, BTreeSet};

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
            match identifiers(expr) {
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
                    format!("depends on an invalid variable '{bad}'"),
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
        let reaches = |from: &str, to: &str| -> bool {
            let mut seen = BTreeSet::new();
            let mut stack = edges(from);
            while let Some(x) = stack.pop() {
                if x == to {
                    return true;
                }
                if seen.insert(x) {
                    stack.extend(edges(x));
                }
            }
            false
        };
        let on_cycle: BTreeSet<&str> = rest.iter().copied().filter(|n| reaches(n, n)).collect();
        // Strongly connected components of the cycle members, each named by its
        // smallest member and drawn by following the smallest next member.
        for n in &on_cycle {
            let comp: BTreeSet<&str> = on_cycle
                .iter()
                .copied()
                .filter(|m| m == n || (reaches(n, m) && reaches(m, n)))
                .collect();
            let Some(&start) = comp.iter().next() else {
                continue;
            };
            let mut path = vec![start];
            let mut cur = start;
            while let Some(next) = edges(cur).into_iter().find(|x| comp.contains(x)) {
                path.push(next);
                if next == start || path.len() > comp.len() + 1 {
                    break;
                }
                cur = next;
            }
            errors.insert(
                n.to_string(),
                format!("cyclic definition ({})", path.join(" -> ")),
            );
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
                format!("depends on an invalid variable '{bad}'"),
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
    fn invalid_name_reported() {
        let defs = BTreeMap::from([("1x".to_string(), "1".to_string())]);
        let e = Workspace::from_definitions(&defs).unwrap_err();
        assert_eq!(e[0].name, "1x");
    }
}
