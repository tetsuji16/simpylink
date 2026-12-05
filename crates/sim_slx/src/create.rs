//! New SLX packages for models that were not imported (#177, DES-07 §7.2).
//!
//! The layout follows the XML packages written before R2026b, as observed in public
//! files; whether Simulink opens these packages is unverified (#90).
use crate::map::{doc, fmt_num, p_el, system_el, BD, ROOT_SYS};
use crate::opc::OpcPackage;
use crate::xml::XmlElement;
use sim_core::model::{Model, System};

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/vnd.mathworks.simulink.model+xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#;

const RELS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="blockDiagram" Target="simulink/blockdiagram.xml" Type="http://schemas.mathworks.com/simulink/2010/relationships/blockDiagram"/><Relationship Id="coreProperties" Target="metadata/coreProperties.xml" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties"/></Relationships>"#;

const CONFIG_SET_INFO: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<ConfigSetInfo><ConfigSet PartName="/simulink/configSet0.xml" Active="true">Configuration</ConfigSet></ConfigSetInfo>"#;

/// Highest SID in `sys` and its subsystems.
fn max_sid(sys: &System) -> u32 {
    sys.blocks
        .iter()
        .map(|b| b.sid.0.max(b.system.as_ref().map_or(0, max_sid)))
        .max()
        .unwrap_or(0)
}

/// `metadata/coreProperties.xml` with `created`/`modified` = `now` (no release version).
fn core_properties(now: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><cp:category>model</cp:category><dcterms:created xsi:type="dcterms:W3CDTF">{now}</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">{now}</dcterms:modified></cp:coreProperties>"#
    )
}

/// `simulink/configSet0.xml`: the solver settings inside a `Simulink.ConfigSet`.
fn config_set(model: &Model) -> XmlElement {
    let c = &model.config;
    let mut solver = XmlElement::new("Object");
    solver.set_attr("ClassName", "Simulink.SolverCC");
    solver.push(p_el("StartTime", &fmt_num(c.start_time)));
    solver.push(p_el("StopTime", &fmt_num(c.stop_time)));
    solver.push(p_el("SolverName", c.solver.simulink_name()));
    solver.push(p_el("RelTol", &format!("{}", c.rel_tol)));
    solver.push(p_el("AbsTol", &format!("{}", c.abs_tol)));
    solver.push(p_el(
        "MaxStep",
        &c.max_step
            .map(|v| format!("{v}"))
            .unwrap_or_else(|| "auto".into()),
    ));
    if c.solver.is_fixed_step() {
        solver.push(p_el(
            "FixedStep",
            &c.fixed_step
                .map(|h| format!("{h}"))
                .unwrap_or_else(|| "auto".into()),
        ));
    }
    let mut set = XmlElement::new("Object");
    set.set_attr("ClassName", "Simulink.ConfigSet");
    set.push(p_el("Name", "Configuration"));
    set.push(solver);
    let mut root = XmlElement::new("ConfigSet");
    root.push(set);
    root
}

/// A new package for `model`, with `now` (UTC, ISO 8601) as the creation time.
pub(crate) fn create_package(model: &Model, now: &str) -> OpcPackage {
    let mut pkg = OpcPackage::default();
    pkg.set_part("[Content_Types].xml", CONTENT_TYPES.as_bytes().to_vec());
    pkg.set_part("_rels/.rels", RELS.as_bytes().to_vec());
    pkg.set_part(
        "metadata/coreProperties.xml",
        core_properties(now).into_bytes(),
    );
    let mut info = XmlElement::new("ModelInformation");
    info.set_attr("Version", "1.0");
    let mut m = XmlElement::new("Model");
    m.set_attr("Name", &model.name);
    let mut root_ref = XmlElement::new("System");
    root_ref.set_attr("Ref", "system_root");
    root_ref.self_closing = true;
    m.push(root_ref);
    info.push(m);
    pkg.set_part(BD, doc(info));
    pkg.set_part(
        "simulink/configSetInfo.xml",
        CONFIG_SET_INFO.as_bytes().to_vec(),
    );
    pkg.set_part("simulink/configSet0.xml", doc(config_set(model)));
    let mut subsystems = vec![];
    let mut root = system_el(&model.root, true, &mut subsystems, None);
    root.children.insert(
        0,
        crate::xml::XmlNode::Element(p_el("SIDHighWatermark", &max_sid(&model.root).to_string())),
    );
    pkg.set_part(ROOT_SYS, doc(root));
    for (name, el) in subsystems {
        pkg.set_part(&name, doc(el));
    }
    pkg
}

/// The current time as `YYYY-MM-DDTHH:MM:SSZ` (UTC).
pub(crate) fn utc_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    utc_from_unix(secs)
}

/// `secs` since 1970-01-01 as `YYYY-MM-DDTHH:MM:SSZ` (proleptic Gregorian calendar).
pub(crate) fn utc_from_unix(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_times_format_as_utc() {
        assert_eq!(utc_from_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_from_unix(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_from_unix(1_796_428_800 + 3_661), "2026-12-05T01:01:01Z");
    }

    #[test]
    fn core_properties_use_the_given_time() {
        let pkg = create_package(&Model::new("m"), "2026-12-05T01:02:03Z");
        let core = String::from_utf8_lossy(&pkg.part("metadata/coreProperties.xml").unwrap().data)
            .to_string();
        assert!(core.contains(">2026-12-05T01:02:03Z</dcterms:created>"));
        assert!(core.contains(">2026-12-05T01:02:03Z</dcterms:modified>"));
    }
}
