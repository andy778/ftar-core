//! Tool catalogue: names, descriptions and JSON-Schema for the arguments.

use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct ToolInfo {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON Schema (draft 2020-12) of the argument object.
    pub input_schema: Value,
}

impl ToolInfo {
    pub fn to_json(&self) -> Value {
        json!({ "name": self.name, "description": self.description, "inputSchema": self.input_schema })
    }
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

pub fn tools() -> Vec<ToolInfo> {
    let mut all = tree_tools();
    all.extend(event_tools());
    all.extend(analysis_tools());
    all
}

fn tool(name: &'static str, description: &'static str, input_schema: Value) -> ToolInfo {
    ToolInfo {
        name,
        description,
        input_schema,
    }
}

fn doc_arg() -> Value {
    json!({ "type": "string", "description": "Document id; defaults to the most recently opened document." })
}

fn kind_arg() -> Value {
    json!({ "type": "string", "description": "Event kind: one-letter file code (A O X P H B U E D M I T C N) or name (and, or, basic, undeveloped, intermediate, condition, ...)." })
}

fn tree_tools() -> Vec<ToolInfo> {
    let doc = doc_arg();
    let path = json!({ "type": "array", "items": { "type": "integer", "minimum": 0 }, "description": "Child indices from the root; [] is the root." });
    let kind = kind_arg();
    vec![
        tool(
            "tree_open",
            "Open a .fta tree with its .ped database, or a .ftt text-format tree (tree and events in one file). Transfer-in trees are inlined unless raw=true (use raw for editing).",
            obj(
                json!({ "path": {"type":"string"}, "raw": {"type":"boolean"} }),
                &["path"],
            ),
        ),
        tool(
            "tree_new",
            "Create an empty tree (an intermediate top event with one OR gate).",
            obj(json!({ "name": {"type":"string"} }), &[]),
        ),
        tool(
            "tree_close",
            "Close a document. A document with unsaved changes is only closed with discard=true (the changes are lost).",
            obj(json!({ "doc": doc, "discard": {"type":"boolean"} }), &[]),
        ),
        tool("tree_list", "List open documents.", obj(json!({}), &[])),
        tool(
            "tree_info",
            "Summary of a document: counts, note, database name.",
            obj(json!({ "doc": doc }), &[]),
        ),
        tool(
            "tree_get",
            "Return the node at `path` as JSON, down to `depth` levels (default: whole subtree).",
            obj(
                json!({ "doc": doc, "path": path, "depth": {"type":"integer","minimum":0} }),
                &[],
            ),
        ),
        tool(
            "tree_validate",
            "Structural problems that would stop an analysis (child counts, missing ids).",
            obj(json!({ "doc": doc }), &[]),
        ),
        tool(
            "tree_edit",
            "Edit the tree. `op` is one of insert_child, delete, move (cut and paste a branch: `path` to `new_parent`, at `index` or appended), copy (paste a copy of the branch at `path` under `new_parent`), reorder, change_type, set_id, set_text, set_note, set_database (`name`: the .ped file the tree takes its events from: a file name, or a path relative to the tree such as ../library/sensors.ped so several trees share one; an existing file's events are read in; empty detaches). Each edit is undoable.",
            obj(
                json!({
                  "doc": doc,
                  "op": {"type":"string","enum":["insert_child","delete","move","copy","reorder","change_type","set_id","set_text","set_note","set_database"]},
                  "parent": path, "index": {"type":"integer","minimum":0}, "path": path, "new_parent": path,
                  "kind": kind, "id": {"type":"string"}, "text": {"type":"string"}, "note": {"type":"string"}, "name": {"type":"string"}
                }),
                &["op"],
            ),
        ),
        tool(
            "tree_undo",
            "Undo the last edit.",
            obj(json!({ "doc": doc }), &[]),
        ),
        tool(
            "tree_redo",
            "Redo the last undone edit.",
            obj(json!({ "doc": doc }), &[]),
        ),
        tool(
            "tree_save",
            "Write the tree as .fta and its event database as .ped next to it (named <stem>.ped if the tree has no database name yet). `ped` defaults to true whenever there are events; ped=false writes the tree only. A path ending in .ftt writes the text format: tree and events in that one file (`ped` is ignored).",
            obj(
                json!({ "doc": doc, "path": {"type":"string"}, "ped": {"type":"boolean"} }),
                &[],
            ),
        ),
        tool(
            "tree_export",
            "Draw the tree to an image file: png (default scale 2), svg or a printable html page. The format comes from `format` or the file extension. Page setup (`page_size`, `orientation`, `fit` = fit to one sheet or split across sheets, `scale_percent` for split, `margin_mm`) shapes the html page; with `sheet` (1-based) a png or svg shows that one printed sheet (print preview). Reports the sheet count for html.",
            obj(
                json!({ "doc": doc, "path": {"type":"string"}, "format": {"type":"string","enum":["png","svg","html"]},
                      "scale": {"type":"number","exclusiveMinimum":0}, "title": {"type":"string"}, "probabilities": {"type":"boolean"},
                      "page_size": {"type":"string","enum":["A5","A4","A3","Letter","Legal","Tabloid"]},
                      "orientation": {"type":"string","enum":["landscape","portrait"]},
                      "fit": {"type":"string","enum":["fit","split"]},
                      "scale_percent": {"type":"number","minimum":10,"maximum":400},
                      "margin_mm": {"type":"number","minimum":0,"maximum":40},
                      "sheet": {"type":"integer","minimum":1} }),
                &["path"],
            ),
        ),
    ]
}

fn event_tools() -> Vec<ToolInfo> {
    let doc = doc_arg();
    let kind = kind_arg();
    vec![
        tool(
            "event_list",
            "List primary events in the database.",
            obj(json!({ "doc": doc }), &[]),
        ),
        tool(
            "event_set",
            "Create or update a primary event in the database. `rate` marks `probability` as a failure rate (lambda), `dormant` sets the dormant marker. Ids and descriptions are validated for the .ped format.",
            obj(
                json!({ "doc": doc, "id": {"type":"string"}, "probability": {"type":"number","minimum":0},
                      "description": {"type":"string"}, "rate": {"type":"boolean"}, "dormant": {"type":"boolean"}, "kind": kind }),
                &["id", "probability"],
            ),
        ),
        tool(
            "event_delete",
            "Remove a primary event from the database (undoable). Reports how many tree nodes still use the id.",
            obj(json!({ "doc": doc, "id": {"type":"string"} }), &["id"]),
        ),
        tool(
            "event_usage",
            "Which tree files in the document's folder use primary event `id` from the same database (.ped). Files are read as saved; the open document itself is reported separately from memory. Transfer-in trees count only for the file that holds the event.",
            obj(json!({ "doc": doc, "id": {"type":"string"} }), &["id"]),
        ),
    ]
}

fn analysis_tools() -> Vec<ToolInfo> {
    let doc = doc_arg();
    let order = json!({ "type": "integer", "minimum": 1, "description": "Use cut sets up to this order (default: all)." });
    let unit = json!({ "type": "number", "minimum": 0, "description": "Unit time for failure-rate events (default 1)." });
    vec![
        tool(
            "analysis_cutsets",
            "Minimal cut sets, sorted by order.",
            obj(json!({ "doc": doc, "max_order": order }), &[]),
        ),
        tool(
            "analysis_probability",
            "Cut-set probabilities, top-event probability (inclusion-exclusion with bounds) and event importance. On large trees it stops adding terms after about a second of work; `stopped` then says why, and `top` is the last bound, not exact. When `max_order` left out cut sets, `order_limited` says so and `top` is a lower bound for the tree. XOR gates are analysed as exclusive OR (exactly one input), unlike OpenFTA: `top` is then exact for the whole tree, while cut sets, terms and importances still read XOR as OR; `xor_exclusive` then carries a note saying so. PRIORITY-AND gates are analysed in order (inputs failing from left to right, each event at the constant rate that gives its probability at `unit_time`), unlike OpenFTA: `top` is then exact for the whole tree, while cut sets, terms and importances still read PRIORITY-AND as AND; when a gate's inputs share events or hold a XOR it falls back to AND. `priority_and` carries a note saying which.",
            obj(
                json!({ "doc": doc, "max_order": order, "terms": {"type":"integer","minimum":1}, "unit_time": unit }),
                &[],
            ),
        ),
        tool(
            "analysis_montecarlo",
            "Monte Carlo simulation; deterministic for a given seed. XOR gates are simulated as exclusive OR (exactly one input), unlike OpenFTA; `xor_exclusive` then carries a note saying so. PRIORITY-AND gates are simulated in order (inputs failing from left to right), unlike OpenFTA; `priority_and` then carries a note saying so.",
            obj(
                json!({ "doc": doc, "trials": {"type":"integer","minimum":1}, "seed": {"type":"integer","minimum":0}, "unit_time": unit,
                      "method": {"type":"string","enum":["first_failure","direct"],"description":"first_failure (default, OpenFTA's fast method) or direct."} }),
                &[],
            ),
        ),
        tool(
            "analysis_time",
            "Time-dependent quantification as PFTA does it: probability q, failure intensity w and rate of every gate and event at each time, with parameter distributions sampled. Times, sample size, seed and truncation default to the tree's own (a .ftt file's properties); OpenFTA trees use time 1. Values are means over the samples (q_p05/q_p95 when sampling). importance=true adds each gate's event importance (Birnbaum `marginal`, `criticality`, Fussell-Vesely `diagnostic`, `prognostic`, `raw`, `rrw`).",
            obj(
                json!({ "doc": doc, "times": {"type":"array","items":{"type":"number","minimum":0}},
                      "samples": {"type":"integer","minimum":1}, "seed": {"type":"string"},
                      "order": {"type":"integer","minimum":1,"description":"truncation order of the expansions (1 = rare-event approximation)"},
                      "tolerance": {"type":"number","minimum":0,"exclusiveMaximum":1},
                      "importance": {"type":"boolean"} }),
                &[],
            ),
        ),
        tool(
            "report",
            "OpenFTA-style text report. kind: cutsets, probability, montecarlo, failure_statistics.",
            obj(
                json!({ "doc": doc, "kind": {"type":"string","enum":["cutsets","probability","montecarlo","failure_statistics"]},
                      "max_order": order, "terms": {"type":"integer","minimum":1}, "unit_time": unit,
                      "trials": {"type":"integer","minimum":1}, "seed": {"type":"integer","minimum":0},
                      "method": {"type":"string","enum":["first_failure","direct"]},
                      "time": {"type":"string","description":"Timestamp text for the header (default empty, for reproducible output)."} }),
                &["kind"],
            ),
        ),
    ]
}
