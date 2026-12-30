//! Ownership and differential editing of supported solver configuration fields.
use crate::error::SlxError;
use crate::map::{is_config_set_ref, p_el, UniqueJson, BD};
use crate::opc::OpcPackage;
use crate::xml::{parse_xml, write_xml, XmlElement, XmlNode};
use serde_json::{value::RawValue, Value};
use sim_core::model::SimConfig;
use std::collections::BTreeMap;

const KEYS: &[&str] = &[
    "StartTime",
    "StopTime",
    "RelTol",
    "AbsTol",
    "MaxStep",
    "SolverName",
    "Solver",
    "FixedStep",
];

fn unsupported(detail: impl AsRef<str>) -> SlxError {
    SlxError::Unsupported(format!(
        "cannot edit preserved solver configuration: {}",
        detail.as_ref()
    ))
}

fn unique_json(data: &[u8]) -> Result<Value, SlxError> {
    let UniqueJson(value) = serde_json::from_slice(data)
        .map_err(|_| unsupported("unreadable or ambiguous JSON configuration"))?;
    Ok(value)
}

/// Explicit active ownership wins over conventional filenames. A conflicting or
/// missing declaration is not permission to patch another configuration.
fn selected_part(pkg: &OpcPackage) -> Result<Option<String>, SlxError> {
    let mut declared: Option<String> = None;
    for info in ["simulink/configSetInfo.json", "simulink/configSetInfo.xml"] {
        let Some(part) = pkg.part(info) else { continue };
        let mut active = Vec::new();
        if info.ends_with(".json") {
            let value = unique_json(&part.data)?;
            let entries = value
                .get("ConfigSetInfo")
                .and_then(Value::as_array)
                .ok_or_else(|| unsupported("unreadable ConfigSetInfo"))?;
            for entry in entries {
                match entry.get("Active") {
                    Some(Value::Bool(true)) => {
                        let name = entry
                            .get("PartName")
                            .and_then(Value::as_str)
                            .ok_or_else(|| unsupported("active configuration has no part name"))?;
                        active.push(name.trim_start_matches('/').to_string());
                    }
                    Some(Value::Bool(false)) | None => {}
                    _ => return Err(unsupported("ambiguous active configuration")),
                }
            }
        } else {
            let doc = parse_xml(info, &part.data)?;
            let root = doc
                .root()
                .filter(|r| r.name == "ConfigSetInfo")
                .ok_or_else(|| unsupported("unreadable ConfigSetInfo"))?;
            for entry in root.children_named("ConfigSet") {
                match entry.attr("Active").as_deref() {
                    Some("true") => {
                        let name = entry
                            .attr("PartName")
                            .ok_or_else(|| unsupported("active configuration has no part name"))?;
                        active.push(name.trim_start_matches('/').to_string());
                    }
                    Some("false") | None => {}
                    _ => return Err(unsupported("ambiguous active configuration")),
                }
            }
        }
        let [name] = active.as_slice() else {
            return Err(unsupported("expected exactly one active configuration"));
        };
        if declared.as_ref().is_some_and(|old| old != name) {
            return Err(unsupported("conflicting active configuration declarations"));
        }
        declared = Some(name.clone());
    }
    if let Some(name) = declared {
        if pkg.part(&name).is_none() || !(name.ends_with(".xml") || name.ends_with(".json")) {
            return Err(unsupported(
                "active configuration part is missing or unsupported",
            ));
        }
        return Ok(Some(name));
    }
    if pkg.parts.iter().any(|p| {
        p.name.starts_with("simulink/configSet")
            && (p.name.ends_with(".xml") || p.name.ends_with(".json"))
            && !matches!(
                p.name.as_str(),
                "simulink/configSet0.xml" | "simulink/configSet0.json"
            )
    }) {
        return Err(unsupported(
            "configuration parts have no active declaration",
        ));
    }
    let defaults: Vec<_> = ["simulink/configSet0.json", "simulink/configSet0.xml"]
        .into_iter()
        .filter(|name| pkg.part(name).is_some())
        .collect();
    match defaults.as_slice() {
        [name] => Ok(Some((*name).to_string())),
        [] => Ok(pkg.part(BD).map(|_| BD.to_string())),
        _ => Err(unsupported("ambiguous default configuration")),
    }
}

fn has_properties(e: &XmlElement) -> bool {
    e.children_named("P")
        .any(|p| p.attr("Name").is_some_and(|n| KEYS.contains(&n.as_str())))
}

/// Prefer the one typed SolverCC. Legacy config XML may have a single direct
/// property-owner element; legacy blockdiagram settings must belong to Model.
fn xml_owner(path: &str, root: &XmlElement) -> Result<Vec<usize>, SlxError> {
    if path == BD {
        if root.name == "Model" && has_properties(root) {
            return Ok(vec![]);
        }
        let models: Vec<_> = root
            .children
            .iter()
            .enumerate()
            .filter_map(|(i, n)| match n {
                XmlNode::Element(e) if e.name == "Model" => Some((i, e)),
                _ => None,
            })
            .collect();
        if let [(i, m)] = models.as_slice() {
            if has_properties(m) {
                return Ok(vec![*i]);
            }
        }
        return Err(unsupported("no unique legacy Model property owner"));
    }
    if root.name != "ConfigSet" {
        return Err(unsupported("unrecognized XML configuration root"));
    }
    fn visit(
        e: &XmlElement,
        route: &mut Vec<usize>,
        solvers: &mut Vec<Vec<usize>>,
        legacy: &mut Vec<Vec<usize>>,
    ) -> Result<(), SlxError> {
        let class = e.attr("ClassName");
        if is_config_set_ref(&e.name) || class.as_deref().is_some_and(is_config_set_ref) {
            return Err(unsupported("configuration references are not editable"));
        }
        if e.name == "Object" && class.as_deref() == Some("Simulink.SolverCC") {
            solvers.push(route.clone());
        }
        if matches!(e.name.as_str(), "Object" | "ConfigSet") && has_properties(e) {
            legacy.push(route.clone());
        }
        for (i, node) in e.children.iter().enumerate() {
            if let XmlNode::Element(child) = node {
                route.push(i);
                visit(child, route, solvers, legacy)?;
                route.pop();
            }
        }
        Ok(())
    }
    let mut solvers = vec![];
    let mut legacy = vec![];
    visit(root, &mut vec![], &mut solvers, &mut legacy)?;
    match solvers.as_slice() {
        [path] => Ok(path.clone()),
        [] => match legacy.as_slice() {
            [path] => Ok(path.clone()),
            _ => Err(unsupported("no unique XML solver property owner")),
        },
        _ => Err(unsupported("multiple XML solver property owners")),
    }
}

fn xml_at<'a>(root: &'a XmlElement, path: &[usize]) -> Option<&'a XmlElement> {
    let Some((&i, rest)) = path.split_first() else {
        return Some(root);
    };
    match root.children.get(i)? {
        XmlNode::Element(e) => xml_at(e, rest),
        _ => None,
    }
}
fn xml_at_mut<'a>(root: &'a mut XmlElement, path: &[usize]) -> Option<&'a mut XmlElement> {
    let Some((&i, rest)) = path.split_first() else {
        return Some(root);
    };
    match root.children.get_mut(i)? {
        XmlNode::Element(e) => xml_at_mut(e, rest),
        _ => None,
    }
}

fn check_aliases(values: &BTreeMap<String, String>) -> Result<(), SlxError> {
    if let (Some(a), Some(b)) = (values.get("SolverName"), values.get("Solver")) {
        if a != b {
            return Err(unsupported("conflicting SolverName and Solver values"));
        }
    }
    Ok(())
}

fn xml_values(owner: &XmlElement) -> Result<BTreeMap<String, String>, SlxError> {
    // Typed solver properties are direct P children. A nested competing
    // property is not a safe write target.
    fn has_nested(e: &XmlElement) -> bool {
        has_properties(e) || e.elements().any(has_nested)
    }
    if owner.name != "Model" && owner.elements().any(has_nested) {
        return Err(unsupported("nested solver property ownership is ambiguous"));
    }
    let mut out = BTreeMap::new();
    for p in owner.children_named("P") {
        if let Some(key) = p.attr("Name") {
            if KEYS.contains(&key.as_str()) && out.insert(key, p.text()).is_some() {
                return Err(unsupported("duplicate solver properties"));
            }
        }
    }
    check_aliases(&out)?;
    Ok(out)
}

type RawObject<'a> = BTreeMap<String, &'a RawValue>;
fn raw_object(raw: &RawValue) -> Result<RawObject<'_>, SlxError> {
    serde_json::from_str(raw.get())
        .map_err(|_| unsupported("unreadable JSON solver property object"))
}
fn raw_member<'a>(map: &RawObject<'a>, key: &str) -> Result<&'a RawValue, SlxError> {
    map.get(key)
        .copied()
        .ok_or_else(|| unsupported("missing JSON solver component"))
}

/// Locate the exact borrowed property-object text. Never serialize the containing
/// JSON document: unknown numeric values may need more precision than f64.
fn json_owner(data: &[u8]) -> Result<&RawValue, SlxError> {
    // Refuse duplicate keys instead of letting last-wins maps conceal competing
    // solver properties. This validation is not used to serialize the document.
    let value = unique_json(data)?;
    if let Some(class) = value.get("_object_class") {
        if class.as_str().is_some_and(is_config_set_ref) {
            return Err(unsupported("configuration references are not editable"));
        }
        if class.as_str() != Some("Simulink.ConfigSet") {
            return Err(unsupported("unrecognized JSON configuration owner"));
        }
    }
    let root: &RawValue =
        serde_json::from_slice(data).map_err(|_| unsupported("unreadable JSON configuration"))?;
    let props = raw_object(raw_member(&raw_object(root)?, "_properties")?)?;
    let components = raw_object(raw_member(&props, "Components")?)?;
    let elements: Vec<&RawValue> =
        serde_json::from_str(raw_member(&components, "_elements")?.get())
            .map_err(|_| unsupported("unreadable JSON solver components"))?;
    let mut selected = None;
    for item in elements {
        let obj = raw_object(item)?;
        let class = obj
            .get("_object_class")
            .and_then(|r| serde_json::from_str::<String>(r.get()).ok());
        if class.as_deref().is_some_and(is_config_set_ref) {
            return Err(unsupported("configuration references are not editable"));
        }
        if class.as_deref() == Some("Simulink.SolverCC") {
            let owner = raw_member(&obj, "_properties")?;
            if selected.replace(owner).is_some() {
                return Err(unsupported("multiple JSON solver property owners"));
            }
        }
    }
    selected.ok_or_else(|| unsupported("no unique JSON solver property owner"))
}
fn json_values(owner: &RawValue) -> Result<BTreeMap<String, String>, SlxError> {
    let mut out = BTreeMap::new();
    for (key, raw) in raw_object(owner)? {
        if KEYS.contains(&key.as_str()) {
            let v: Value = serde_json::from_str(raw.get())
                .map_err(|_| unsupported("unreadable solver property"))?;
            let text = match v {
                Value::String(s) => s,
                Value::Number(_) | Value::Bool(_) => v.to_string(),
                _ => return Err(unsupported("unsupported JSON solver property value")),
            };
            out.insert(key, text);
        }
    }
    check_aliases(&out)?;
    Ok(out)
}

/// Authoritative local configuration when it is unambiguous. The importer may
/// retain its legacy read-only fallback for older unsupported configurations.
pub(crate) fn selected_settings(
    pkg: &OpcPackage,
) -> Result<Option<BTreeMap<String, String>>, SlxError> {
    let Some(path) = selected_part(pkg)? else {
        return Ok(None);
    };
    let part = pkg
        .part(&path)
        .ok_or_else(|| unsupported("missing selected configuration"))?;
    let vals = if path.ends_with(".json") {
        json_values(json_owner(&part.data)?)?
    } else {
        let doc = parse_xml(&path, &part.data)?;
        let root = doc.root().ok_or_else(|| unsupported("missing XML root"))?;
        let route = xml_owner(&path, root)?;
        xml_values(xml_at(root, &route).ok_or_else(|| unsupported("missing XML solver owner"))?)?
    };
    Ok(Some(vals))
}

fn changes(old: &SimConfig, new: &SimConfig) -> Vec<(&'static str, String)> {
    let mut out = vec![];
    for (key, a, b) in [
        ("StartTime", old.start_time, new.start_time),
        ("StopTime", old.stop_time, new.stop_time),
        ("RelTol", old.rel_tol, new.rel_tol),
        ("AbsTol", old.abs_tol, new.abs_tol),
    ] {
        if a != b {
            out.push((key, b.to_string()));
        }
    }
    let optional = |v: Option<f64>| v.map(|x| x.to_string()).unwrap_or_else(|| "auto".into());
    if old.max_step != new.max_step {
        out.push(("MaxStep", optional(new.max_step)));
    }
    if old.solver != new.solver {
        out.push(("SolverName", new.solver.simulink_name().to_string()));
    }
    // Switching between fixed-step methods does not by itself edit FixedStep.
    // Only entering a fixed-step method or changing the effective step rewrites it.
    if new.solver.is_fixed_step()
        && (!old.solver.is_fixed_step() || old.fixed_step != new.fixed_step)
    {
        out.push(("FixedStep", optional(new.fixed_step)));
    }
    out
}
fn concrete_changes(
    changes: &[(&'static str, String)],
    values: &BTreeMap<String, String>,
) -> Vec<(&'static str, String)> {
    let mut writes = vec![];
    for (key, value) in changes {
        if *key == "SolverName" && values.contains_key("Solver") {
            if values.contains_key("SolverName") {
                writes.push(("SolverName", value.clone()));
            }
            writes.push(("Solver", value.clone()));
        } else {
            writes.push((*key, value.clone()));
        }
    }
    writes
}
fn patch_xml(
    path: &str,
    data: &[u8],
    changes: &[(&'static str, String)],
) -> Result<Vec<u8>, SlxError> {
    let mut doc = parse_xml(path, data)?;
    let root = doc
        .root_mut()
        .ok_or_else(|| unsupported("missing XML root"))?;
    let route = xml_owner(path, root)?;
    let owner = xml_at_mut(root, &route).ok_or_else(|| unsupported("missing XML solver owner"))?;
    let writes = concrete_changes(changes, &xml_values(owner)?);
    for (key, value) in writes {
        let existing = owner.children.iter_mut().find_map(|node| match node {
            XmlNode::Element(e) if e.name == "P" && e.attr("Name").as_deref() == Some(key) => {
                Some(e)
            }
            _ => None,
        });
        if let Some(e) = existing {
            if e.elements().next().is_some() {
                return Err(unsupported("nested solver property cannot be edited"));
            }
            e.set_text(&value);
        } else {
            owner.push(p_el(key, &value));
        }
    }
    Ok(write_xml(&doc))
}

fn raw_span(data: &[u8], raw: &RawValue) -> Result<(usize, usize), SlxError> {
    let start = (raw.get().as_ptr() as usize)
        .checked_sub(data.as_ptr() as usize)
        .ok_or_else(|| unsupported("cannot locate original JSON property"))?;
    let end = start
        .checked_add(raw.get().len())
        .ok_or_else(|| unsupported("cannot locate original JSON property"))?;
    if data.get(start..end) != Some(raw.get().as_bytes()) {
        return Err(unsupported("cannot locate original JSON property"));
    }
    Ok((start, end))
}
fn json_string(text: &str) -> Result<String, SlxError> {
    serde_json::to_string(text).map_err(|_| unsupported("cannot encode JSON property"))
}
fn patch_json(data: &[u8], changes: &[(&'static str, String)]) -> Result<Vec<u8>, SlxError> {
    let owner = json_owner(data)?;
    let props = raw_object(owner)?;
    let writes = concrete_changes(changes, &json_values(owner)?);
    let mut edits = vec![];
    let mut insert = String::new();
    for (key, value) in writes {
        if let Some(raw) = props.get(key) {
            let (a, b) = raw_span(data, raw)?;
            // Preserve the property's numeric representation when a numeric field
            // remains numeric. 'auto' and solver names require strings.
            let replacement = if serde_json::from_str::<Value>(raw.get())
                .is_ok_and(|v| v.is_number())
                && value.parse::<f64>().is_ok_and(f64::is_finite)
            {
                value
            } else {
                json_string(&value)?
            };
            edits.push((a, b, replacement));
        } else {
            if !props.is_empty() || !insert.is_empty() {
                insert.push(',');
            }
            insert.push_str(&json_string(key)?);
            insert.push(':');
            insert.push_str(&json_string(&value)?);
        }
    }
    if !insert.is_empty() {
        let (_, end) = raw_span(data, owner)?;
        let at = end
            .checked_sub(1)
            .filter(|i| data.get(*i) == Some(&b'}'))
            .ok_or_else(|| unsupported("cannot locate JSON solver property object end"))?;
        edits.push((at, at, insert));
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = data.to_vec();
    for (a, b, replacement) in edits {
        out.splice(a..b, replacement.bytes());
    }
    Ok(out)
}

fn matches_value(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(a), Ok(b)) => a.is_finite() && b.is_finite() && a == b,
        _ => false,
    }
}

pub(crate) fn patch_settings(
    pkg: &mut OpcPackage,
    old: &SimConfig,
    new: &SimConfig,
) -> Result<(), SlxError> {
    let changes = changes(old, new);
    if changes.is_empty() {
        return Ok(());
    }
    for (key, value) in &changes {
        if *key == "FixedStep"
            && value != "auto"
            && !value.parse::<f64>().is_ok_and(|v| v.is_finite() && v > 0.0)
        {
            return Err(unsupported("FixedStep must be positive and finite or auto"));
        }
        if *key != "SolverName"
            && value != "auto"
            && !value.parse::<f64>().is_ok_and(f64::is_finite)
        {
            return Err(unsupported("non-finite solver setting"));
        }
    }
    let path = selected_part(pkg)?.ok_or_else(|| unsupported("no local solver configuration"))?;
    let data = &pkg
        .part(&path)
        .ok_or_else(|| unsupported("missing selected configuration"))?
        .data;
    let patched = if path.ends_with(".json") {
        patch_json(data, &changes)?
    } else {
        patch_xml(&path, data, &changes)?
    };
    pkg.set_part(&path, patched);
    // Confirm the same authoritative reader sees every requested edited field.
    let actual = selected_settings(pkg)?
        .ok_or_else(|| unsupported("edited configuration cannot be read back"))?;
    for (key, expected) in changes {
        let got = if key == "SolverName" {
            actual.get("SolverName").or_else(|| actual.get("Solver"))
        } else {
            actual.get(key)
        };
        if !got.is_some_and(|v| matches_value(v, &expected)) {
            return Err(unsupported(format!("edited {key} cannot be read back")));
        }
    }
    Ok(())
}
