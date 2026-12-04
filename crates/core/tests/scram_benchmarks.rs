#![allow(clippy::unwrap_used, clippy::panic)]
//! ftar against SCRAM's benchmark fault trees (#189).
//!
//! The trees in `tests/data/scram` are in the Open-PSA Model Exchange Format
//! (MEF), copied from SCRAM (see the README there). Each test converts them
//! to ftar's text format and compares ftar's results with the values SCRAM's
//! own tests expect (`tests/bench_*_tests.cc`):
//!
//! * the minimal cut sets, or their number by order where SCRAM lists no sets;
//! * "exact": SCRAM's BDD probability, compared with ftar's inclusion-exclusion
//!   when it can use every term;
//! * "rare event": the sum of the cut set probabilities, capped at 1;
//! * importance under the rare-event approximation (Chinese tree).
//!
//! The expected numbers are SCRAM's as printed in its tests; the tolerances
//! are half a unit in the last printed digit.

use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use ftar_core::analysis::{self, CutSet, ProbabilityOptions};
use ftar_core::quant::{self, GateResult, QuantOptions};
use ftar_core::text::{TextDocument, parse_text, parse_text_ast};

// ------------------------------------------------------------- MEF reader

/// An XML element. Text content is not kept: the subset of the MEF these
/// files use holds everything ftar needs in names and attributes.
struct Element {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Element>,
}

impl Element {
    fn attr(&self, key: &str) -> &str {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .unwrap_or_else(|| panic!("<{}> has no `{key}`", self.name))
    }

    /// Every `<name>` below this element, with the prefix its components give
    /// it: a definition in `<define-component name="t">` is `t.NAME`.
    fn find_all<'a>(&'a self, name: &str, prefix: &str, out: &mut Vec<(String, &'a Element)>) {
        for c in &self.children {
            if c.name == name {
                out.push((prefix.to_string(), c));
            } else if c.name == "define-component" {
                c.find_all(name, &format!("{prefix}{}.", c.attr("name")), out);
            } else {
                c.find_all(name, prefix, out);
            }
        }
    }

    /// Children that are part of the model (not labels or attributes).
    fn content(&self) -> impl Iterator<Item = &Element> {
        self.children
            .iter()
            .filter(|c| c.name != "label" && c.name != "attributes")
    }
}

/// Reads the plain XML of these files: elements and attributes, with
/// comments, declarations and text skipped.
fn parse_xml(src: &str) -> Element {
    let mut stack = vec![Element {
        name: String::new(),
        attrs: Vec::new(),
        children: Vec::new(),
    }];
    let mut rest = src;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        let skip = [("<!--", "-->"), ("<?", "?>")]
            .into_iter()
            .find(|(open, _)| rest.starts_with(open));
        if let Some((_, close)) = skip {
            rest = &rest[rest.find(close).unwrap() + close.len()..];
            continue;
        }
        let end = rest.find('>').unwrap();
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            let done = stack.pop().unwrap();
            assert_eq!(done.name, name.trim(), "mismatched closing tag");
            stack.last_mut().unwrap().children.push(done);
        } else {
            let (tag, empty) = tag.strip_suffix('/').map_or((tag, false), |t| (t, true));
            let element = parse_tag(tag);
            if empty {
                stack.last_mut().unwrap().children.push(element);
            } else {
                stack.push(element);
            }
        }
    }
    assert_eq!(stack.len(), 1, "unclosed element");
    stack.pop().unwrap()
}

fn parse_tag(tag: &str) -> Element {
    let tag = tag.trim();
    let name_end = tag.find(char::is_whitespace).unwrap_or(tag.len());
    let mut rest = &tag[name_end..];
    let mut attrs = Vec::new();
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim().to_string();
        let value = rest[eq + 1..].trim_start();
        let quote = value.chars().next().unwrap();
        let close = value[1..].find(quote).unwrap() + 1;
        attrs.push((key, value[1..close].to_string()));
        rest = &value[close + 1..];
    }
    Element {
        name: tag[..name_end].to_string(),
        attrs,
        children: Vec::new(),
    }
}

// ------------------------------------------------- MEF to ftar's text format

/// Writes `Gate:` paragraphs for a gate's formula. Nested formulas become
/// gates of their own, named after the gate (`G_f1`, `G_f2`, ...).
struct Writer {
    out: String,
    nested: usize,
    /// Every gate and event name, with its component prefix.
    defined: HashSet<String>,
    /// The component prefix of the gate being written.
    prefix: String,
}

impl Writer {
    fn gate(&mut self, id: &str, formula: &Element) {
        let (kind, args): (String, Vec<&Element>) = match formula.name.as_str() {
            "and" => ("AND".into(), formula.content().collect()),
            "or" => ("OR".into(), formula.content().collect()),
            "atleast" => (
                format!("VOTE({})", formula.attr("min")),
                formula.content().collect(),
            ),
            _ if is_reference(formula) => ("NULL".into(), vec![formula]),
            other => panic!("MEF formula <{other}> is not converted"),
        };
        let inputs: Vec<String> = args.into_iter().map(|a| self.input(id, a)).collect();
        // Nested gates are written first; the top gate is the first unused one either way.
        writeln!(
            self.out,
            "Gate: {id}\n- type: {kind}\n- inputs: {}\n",
            inputs.join(", ")
        )
        .unwrap();
    }

    fn input(&mut self, gate: &str, arg: &Element) -> String {
        if is_reference(arg) {
            // A name inside a component means the component's own definition if it has one.
            let local = format!("{}{}", self.prefix, arg.attr("name"));
            return if self.defined.contains(&local) {
                local
            } else {
                arg.attr("name").to_string()
            };
        }
        self.nested += 1;
        let id = format!("{gate}_f{}", self.nested);
        self.gate(&id, arg);
        id
    }
}

fn is_reference(e: &Element) -> bool {
    matches!(
        e.name.as_str(),
        "gate" | "basic-event" | "house-event" | "event"
    )
}

/// What to do with basic events' probabilities.
#[derive(Clone, Copy, PartialEq)]
enum Probabilities {
    /// Each must be a `<float>`.
    Read,
    /// 0.5 for every event, for trees whose events use models ftar does not
    /// convert (only their cut sets are compared).
    Ignore,
}

/// The `.ftt` text of the model in `files` (paths under `tests/data/scram`).
fn to_ftt(files: &[&str], probabilities: Probabilities) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/scram");
    let docs: Vec<Element> = files
        .iter()
        .map(|f| parse_xml(&std::fs::read_to_string(dir.join(f)).unwrap()))
        .collect();
    let all = |kind: &str| {
        let mut out = Vec::new();
        for d in &docs {
            d.find_all(kind, "", &mut out);
        }
        out
    };
    let gates = all("define-gate");
    let basic = all("define-basic-event");
    let house = all("define-house-event");
    let name = |(prefix, e): &(String, &Element)| format!("{prefix}{}", e.attr("name"));

    let mut w = Writer {
        out: "- times: 1\n\n".into(),
        nested: 0,
        defined: gates.iter().chain(&basic).chain(&house).map(name).collect(),
        prefix: String::new(),
    };
    for g in &gates {
        let formula: Vec<&Element> = g.1.content().collect();
        assert_eq!(formula.len(), 1, "gate {} has one formula", name(g));
        w.prefix.clone_from(&g.0);
        w.gate(&name(g), formula[0]);
    }
    for e in &basic {
        let value = match probabilities {
            Probabilities::Read => single_value(e.1, "float"),
            Probabilities::Ignore => "0.5",
        };
        writeln!(w.out, "Event: {}\n- probability: {value}\n", name(e)).unwrap();
    }
    for e in &house {
        let model = match single_value(e.1, "constant") {
            "true" => "True",
            "false" => "False",
            other => panic!("house event value {other}"),
        };
        writeln!(
            w.out,
            "Event: {}\n- appearance: House\n- model_type: {model}\n",
            name(e)
        )
        .unwrap();
    }
    w.out
}

/// The value of an event's only expression, which must be a `kind`.
fn single_value<'a>(event: &'a Element, kind: &str) -> &'a str {
    let expr: Vec<&Element> = event.content().collect();
    assert!(
        expr.len() == 1 && expr[0].name == kind,
        "event {} needs one <{kind}>",
        event.attr("name")
    );
    expr[0].attr("value")
}

fn load(files: &[&str]) -> TextDocument {
    parse_text(to_ftt(files, Probabilities::Read).as_bytes()).unwrap()
}

// ---------------------------------------------------------------- checks

fn sets(cut_sets: &[CutSet]) -> BTreeSet<BTreeSet<String>> {
    cut_sets
        .iter()
        .map(|cs| cs.iter().map(str::to_string).collect())
        .collect()
}

fn expect_sets(cut_sets: &[CutSet], expected: &[&[&str]]) {
    let expected: BTreeSet<BTreeSet<String>> = expected
        .iter()
        .map(|s| s.iter().map(|e| e.to_string()).collect())
        .collect();
    assert_eq!(sets(cut_sets), expected);
}

/// Number of cut sets of each order, from order 1 (SCRAM's `ProductDistribution`).
fn distribution(cut_sets: &[CutSet]) -> Vec<usize> {
    let max = cut_sets.iter().map(CutSet::len).max().unwrap_or(0);
    let mut d = vec![0; max];
    for cs in cut_sets {
        d[cs.len() - 1] += 1;
    }
    d
}

fn close(what: &str, actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: ftar {actual:e}, SCRAM {expected:e} (±{tolerance:e})"
    );
}

/// ftar's exact top probability: inclusion-exclusion with every term.
fn exact(doc: &TextDocument) -> f64 {
    let r =
        analysis::probability_report(&doc.tree, &doc.db, &ProbabilityOptions::default()).unwrap();
    assert!(r.exact, "all terms used");
    r.top
}

fn rare_event(doc: &TextDocument, cut_sets: &[CutSet]) -> f64 {
    analysis::top_probability(cut_sets, &doc.db)
        .unwrap()
        .rare_event
}

// ------------------------------------------------------ small trees, exact

#[test]
fn theatre() {
    let doc = load(&["Theatre/theatre.xml"]);
    let cs = analysis::minimal_cut_sets(&doc.tree).unwrap();
    expect_sets(
        &cs,
        &[&["Gen_Fail", "Mains_Fail"], &["Mains_Fail", "Relay_Fail"]],
    );
    close("exact", exact(&doc), 0.00207, 1e-12);
    close("rare event", rare_event(&doc, &cs), 0.00210, 1e-12);
}

#[test]
fn lift() {
    let doc = load(&["Lift/lift.xml"]);
    let cs = analysis::minimal_cut_sets(&doc.tree).unwrap();
    expect_sets(
        &cs,
        &[
            &["LMD_1"],
            &["DPD_1"],
            &["DM_1"],
            &["PS_1"],
            &["DOD_1"],
            &["DOD_2"],
            &["DMS_1"],
            &["CP_1"],
            &["DMS_2"],
            &["LMD_2"],
            &["LPD_1"],
            &["D_1"],
        ],
    );
    close("exact", exact(&doc), 1.19999e-5, 5e-11);
}

#[test]
fn ne574() {
    let doc = load(&["ne574/ne574.xml"]);
    let cs = analysis::minimal_cut_sets(&doc.tree).unwrap();
    expect_sets(
        &cs,
        &[
            &["C"],
            &["D", "F"],
            &["D", "G"],
            &["D", "B"],
            &["H", "I", "F"],
            &["H", "I", "G"],
            &["H", "I", "B"],
        ],
    );
    close("exact", exact(&doc), 0.662208, 5e-7);
    close("rare event", rare_event(&doc, &cs), 1.0, 0.0);
}

/// HIPPS's events use time-dependent models (GLM, periodic tests) that are
/// not converted, so only its cut sets are compared: a 2-out-of-3 gate.
#[test]
fn hipps_cut_sets_with_a_two_out_of_three_gate() {
    let ftt = to_ftt(&["HIPPS/HIPPS.xml"], Probabilities::Ignore);
    let doc = parse_text(ftt.as_bytes()).unwrap();
    let cs = analysis::minimal_cut_sets(&doc.tree).unwrap();
    assert_eq!(distribution(&cs), [6, 3]);
}

#[test]
fn two_train() {
    let doc = load(&["TwoTrain/two_train.xml"]);
    let cs = analysis::minimal_cut_sets(&doc.tree).unwrap();
    expect_sets(
        &cs,
        &[
            &["ValveOne", "ValveTwo"],
            &["ValveOne", "PumpTwo"],
            &["ValveTwo", "PumpOne"],
            &["PumpOne", "PumpTwo"],
        ],
    );
    close("exact", exact(&doc), 0.7225, 1e-12);
    close("rare event", rare_event(&doc, &cs), 1.0, 0.0);
}

/// Three Motor has house events, which only `ftar time` simplifies cut sets
/// with, so this one goes through the time-dependent analysis.
#[test]
fn three_motor_with_house_events() {
    let ast =
        parse_text_ast(to_ftt(&["ThreeMotor/three_motor.xml"], Probabilities::Read).as_bytes())
            .unwrap();
    let exact_opts = QuantOptions {
        importance: false,
        ..QuantOptions::default()
    };
    let full = quant::analyse(&ast, &exact_opts).unwrap();
    let top = top_gate(&full.gates);
    let found: BTreeSet<BTreeSet<String>> = top
        .cut_sets
        .iter()
        .map(|c| c.events.iter().cloned().collect())
        .collect();
    let expected: BTreeSet<BTreeSet<String>> = [
        &["K5"][..],
        &["S1", "T2"],
        &["K1", "T2"],
        &["T1inc", "T2"],
        &["T2", "T2inc", "T3inc", "T4inc"],
        &["KT3inc", "T2", "T2inc", "T3inc"],
        &["KT2inc", "T2", "T2inc", "T4inc"],
        &["KT2inc", "KT3inc", "T2", "T2inc"],
        &["KT1inc", "T2", "T3inc", "T4inc"],
        &["KT1inc", "KT3inc", "T2", "T3inc"],
        &["KT1inc", "KT2inc", "T2", "T4inc"],
        &["KT1inc", "KT2inc", "KT3inc", "T2"],
    ]
    .iter()
    .map(|s| s.iter().map(|e| e.to_string()).collect())
    .collect();
    assert_eq!(found, expected);
    close("exact", top.series.q[0], 0.0211538, 5e-8);

    let rare_opts = QuantOptions {
        computational_order: Some(1),
        importance: false,
        ..QuantOptions::default()
    };
    let rare = quant::analyse(&ast, &rare_opts).unwrap();
    close(
        "rare event",
        top_gate(&rare.gates).series.q[0],
        0.0212013,
        5e-8,
    );
}

fn top_gate(gates: &[GateResult]) -> &GateResult {
    let tops: Vec<&GateResult> = gates.iter().filter(|g| g.is_top_gate).collect();
    assert_eq!(tops.len(), 1);
    tops[0]
}

// ------------------------------------------------ larger trees, rare event

#[test]
fn autogenerated_200_events_up_to_order_15() {
    let doc = load(&["Autogenerated/200_event.xml"]);
    let cs = analysis::minimal_cut_sets_limited(&doc.tree, 15).unwrap();
    assert_eq!(cs.len(), 287);
    close("rare event", rare_event(&doc, &cs), 0.794828, 5e-7);
}

#[test]
fn baobab2() {
    let doc = load(&["Baobab/baobab2.xml", "Baobab/baobab2-basic-events.xml"]);
    let cs = analysis::minimal_cut_sets(&doc.tree).unwrap();
    assert_eq!(cs.len(), 4805);
    assert_eq!(distribution(&cs), [0, 6, 121, 268, 630, 3780]);
}

fn baobab1_doc() -> TextDocument {
    load(&["Baobab/baobab1.xml", "Baobab/baobab1-basic-events.xml"])
}

#[test]
fn baobab1_up_to_order_4() {
    let doc = baobab1_doc();
    let cs = analysis::minimal_cut_sets_limited(&doc.tree, 4).unwrap();
    assert_eq!(cs.len(), 72);
    let events: HashSet<&str> = cs.iter().flat_map(CutSet::iter).collect();
    assert_eq!(events.len(), 40);
}

#[test]
fn baobab1_up_to_order_8() {
    let doc = baobab1_doc();
    let cs = analysis::minimal_cut_sets_limited(&doc.tree, 8).unwrap();
    assert_eq!(cs.len(), 25892);
    assert_eq!(distribution(&cs), [0, 1, 1, 70, 400, 2212, 14748, 8460]);
}

/// All 46188 cut sets take ftar about 4.5 minutes in a release build (SCRAM
/// needs seconds), so this one only runs when asked:
/// `cargo test --release -p ftar-core --test scram_benchmarks -- --ignored`.
#[test]
#[ignore = "about 4.5 minutes in a release build"]
fn baobab1_all_cut_sets() {
    let doc = baobab1_doc();
    let cs = analysis::minimal_cut_sets(&doc.tree).unwrap();
    assert_eq!(cs.len(), 46188);
    assert_eq!(
        distribution(&cs),
        [0, 1, 1, 70, 400, 2212, 14748, 8460, 10624, 6600, 3072]
    );
    close("rare event", rare_event(&doc, &cs), 1.6815e-6, 5e-11);
}

// --------------------------------------------- Chinese tree, with importance

/// SCRAM's rare-event importance factors for the Chinese tree: the number of
/// cut sets with the event, then MIF (Birnbaum), CIF (criticality), DIF
/// (diagnostic), RAW and RRW.
const CHINESE_IMPORTANCE: [(&str, [f64; 6]); 25] = [
    (
        "e17",
        [88.0, 6.5536e-06, 2.72814e-05, 0.0200267, 1.00134, 1.00003],
    ),
    (
        "e18",
        [88.0, 6.5536e-06, 2.72814e-05, 0.0200267, 1.00134, 1.00003],
    ),
    (
        "e21",
        [136.0, 2.944e-06, 1.22553e-05, 0.020012, 1.0006, 1.00001],
    ),
    (
        "e19",
        [92.0, 5.312e-06, 2.21128e-05, 0.0200217, 1.00108, 1.00002],
    ),
    (
        "e20",
        [92.0, 5.312e-06, 2.21128e-05, 0.0200217, 1.00108, 1.00002],
    ),
    (
        "e9",
        [48.0, 6.78912e-05, 0.000282618, 0.020277, 1.01385, 1.00028],
    ),
    (
        "e10",
        [48.0, 6.78912e-05, 0.000282618, 0.020277, 1.01385, 1.00028],
    ),
    (
        "e11",
        [48.0, 6.78912e-05, 0.000282618, 0.020277, 1.01385, 1.00028],
    ),
    (
        "e12",
        [136.0, 0.000108314, 0.000450888, 0.0204419, 1.02209, 1.00045],
    ),
    (
        "e13",
        [136.0, 0.000108314, 0.000450888, 0.0204419, 1.02209, 1.00045],
    ),
    ("e1", [40.0, 0.080002, 0.333033, 0.346372, 17.3186, 1.49932]),
    ("e2", [40.0, 0.080002, 0.333033, 0.346372, 17.3186, 1.49932]),
    ("e3", [40.0, 0.080002, 0.333033, 0.346372, 17.3186, 1.49932]),
    (
        "e4",
        [21.0, 0.0600499, 0.249976, 0.264977, 13.2488, 1.33329],
    ),
    (
        "e5",
        [21.0, 0.0600499, 0.249976, 0.264977, 13.2488, 1.33329],
    ),
    (
        "e6",
        [21.0, 0.0600499, 0.249976, 0.264977, 13.2488, 1.33329],
    ),
    (
        "e7",
        [21.0, 0.0600499, 0.249976, 0.264977, 13.2488, 1.33329],
    ),
    (
        "e14",
        [52.0, 5.8112e-06, 2.41909e-05, 0.0200237, 1.00119, 1.00002],
    ),
    (
        "e15",
        [52.0, 5.8112e-06, 2.41909e-05, 0.0200237, 1.00119, 1.00002],
    ),
    (
        "e16",
        [52.0, 5.8112e-06, 2.41909e-05, 0.0200237, 1.00119, 1.00002],
    ),
    (
        "e22",
        [154.0, 1.14688e-05, 4.77424e-05, 0.0200468, 1.00234, 1.00005],
    ),
    (
        "e23",
        [154.0, 1.14688e-05, 4.77424e-05, 0.0200468, 1.00234, 1.00005],
    ),
    (
        "e24",
        [154.0, 1.14688e-05, 4.77424e-05, 0.0200468, 1.00234, 1.00005],
    ),
    (
        "e25",
        [154.0, 1.14688e-05, 4.77424e-05, 0.0200468, 1.00234, 1.00005],
    ),
    (
        "e8",
        [180.0, 0.00020567, 0.000856166, 0.020839, 1.04195, 1.00086],
    ),
];

/// Half a unit in the 6th significant digit, SCRAM's printed precision.
fn six_digits(x: f64) -> f64 {
    0.5 * 10f64.powi(x.abs().log10().floor() as i32 - 5)
}

#[test]
fn chinese_cut_sets_and_rare_event_probability() {
    let doc = load(&["Chinese/chinese.xml", "Chinese/chinese-basic-events.xml"]);
    let cs = analysis::minimal_cut_sets(&doc.tree).unwrap();
    assert_eq!(cs.len(), 392);
    assert_eq!(distribution(&cs), [0, 12, 0, 24, 188, 168]);
    close("rare event", rare_event(&doc, &cs), 0.004804, 5e-7);

    for (id, [count, ..]) in CHINESE_IMPORTANCE {
        let with = cs.iter().filter(|c| c.contains(id)).count();
        assert_eq!(with as f64, count, "cut sets with {id}");
    }
}

/// OpenFTA's importance (the share of the top probability from the cut sets
/// with the event) is SCRAM's CIF when the top probability is the rare-event
/// sum: one inclusion-exclusion term.
#[test]
fn chinese_openfta_importance_is_the_criticality() {
    let doc = load(&["Chinese/chinese.xml", "Chinese/chinese-basic-events.xml"]);
    let opts = ProbabilityOptions {
        terms: 1,
        ..ProbabilityOptions::default()
    };
    let r = analysis::probability_report(&doc.tree, &doc.db, &opts).unwrap();
    for (id, [_, _, cif, ..]) in CHINESE_IMPORTANCE {
        let e = r.events.iter().find(|e| e.id == id).unwrap();
        close(id, e.importance_pct / 100.0, cif, six_digits(cif));
    }
}

/// `ftar time` at computational order 1 (the rare-event approximation).
/// Its diagnostic importance (Fussell-Vesely, PFTA's definition) is SCRAM's
/// CIF, and its RRW is SCRAM's. MIF, RAW and SCRAM's DIF are defined
/// differently under the approximation and are not compared: PFTA takes
/// `T[e=1]` as the cut sets with `e` removed and then minimised, SCRAM the
/// rare-event sum with `p(e) = 1` (docs/VERIFICATION.md).
#[test]
fn chinese_time_analysis_importance() {
    let ast = parse_text_ast(
        to_ftt(
            &["Chinese/chinese.xml", "Chinese/chinese-basic-events.xml"],
            Probabilities::Read,
        )
        .as_bytes(),
    )
    .unwrap();
    let opts = QuantOptions {
        computational_order: Some(1),
        ..QuantOptions::default()
    };
    let r = quant::analyse(&ast, &opts).unwrap();
    let top = top_gate(&r.gates);
    close("rare event", top.series.q[0], 0.004804, 5e-7);
    for (id, [_, _, cif, _, _, rrw]) in CHINESE_IMPORTANCE {
        let i = top.importances.iter().find(|i| i.event == id).unwrap();
        close(&format!("{id} CIF"), i.diagnostic[0], cif, six_digits(cif));
        close(
            &format!("{id} RRW"),
            i.risk_reduction_worth[0],
            rrw,
            six_digits(rrw),
        );
    }
}
