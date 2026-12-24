//! Lossless XML attribute order and quote normalisation (Issue #84 §H).
use sim_slx::xml::*;

#[test]
fn xml_attr_order_and_single_quote_normalisation() {
    let d = parse_xml("t", b"<A b=\"1\" a=\"2\"/>").unwrap();
    assert_eq!(
        d.root().unwrap().attrs,
        vec![("b".into(), "1".into()), ("a".into(), "2".into())]
    );
    assert_eq!(write_xml(&d), b"<A b=\"1\" a=\"2\"/>");

    let d = parse_xml("t", b"<A x='q\"'/>").unwrap();
    assert_eq!(d.root().unwrap().attr("x").as_deref(), Some("q\""));
    assert_eq!(write_xml(&d), b"<A x=\"q&quot;\"/>");
}

#[test]
fn deeply_nested_xml_is_rejected_without_a_stack_overflow() {
    if std::env::var_os("SIMPYLINK_XML_DEPTH_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "deeply_nested_xml_is_rejected_without_a_stack_overflow",
                "--nocapture",
            ])
            .env("SIMPYLINK_XML_DEPTH_CHILD", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "XML depth child failed: {:?}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let xml = format!("{}{}", "<A>".repeat(100_000), "</A>".repeat(100_000));
    match parse_xml("deep.xml", xml.as_bytes()) {
        Err(sim_slx::SlxError::Xml { part, message }) => {
            assert_eq!(part, "deep.xml");
            assert!(message.contains("depth limit"), "{message}");
        }
        Ok(doc) => {
            // Dropping this normal parsed tree on baseline overflows the thread stack.
            drop(doc);
            panic!("deep document should have returned an error");
        }
        Err(err) => panic!("unexpected error {err}"),
    }
}

#[test]
fn xml_depth_includes_empty_elements_and_accepts_exact_limit() {
    for (depth, leaves, okay) in [
        (255, "<A/>", true),
        (256, "<A/>", false),
        (256, "", true),
        (257, "", false),
    ] {
        let source = format!("{}{leaves}{}", "<A>".repeat(depth), "</A>".repeat(depth));
        let result = parse_xml("boundary.xml", source.as_bytes());
        if okay {
            let document = result.unwrap();
            let cloned = document.clone();
            assert_eq!(cloned, document);
            assert_eq!(write_xml(&cloned), source.as_bytes());
        } else {
            let Err(sim_slx::SlxError::Xml { part, message }) = result else {
                panic!("expected depth error");
            };
            assert_eq!(part, "boundary.xml");
            assert!(message.contains("depth limit 256"), "{message}");
        }
    }
    // A partially built tree at the limit must be safely dropped on a parse error.
    let incomplete = format!("{}{}", "<A>".repeat(256), "</A>".repeat(255));
    assert!(parse_xml("incomplete.xml", incomplete.as_bytes()).is_err());
}
