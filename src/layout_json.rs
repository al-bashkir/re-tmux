// Copyright (c) 2010 Nicholas Marriott <nicholas.marriott@gmail.com>
//
// Permission to use, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
//
// The JSON (version 2) layout format, without the layout cells and the panes: the reading and the
// writing of the layout string, as plain values. layout_custom.rs turns these values into layout
// cells and back.
//
// The top level of a layout is an object with two keys:
//    "V": version number, currently 2
//    "L": root layout cell
//
// Each cell is an object with:
//    "t": cell type: "h" (horizontal), "v" (vertical) or "p" (pane)
//    "w": cell width
//    "h": cell height
//    "x": horizontal position
//    "y": vertical position
//    "s": the tiled geometry that the cell saved, with the generations of its parent after and
//         before it was floated
//    "g": generation of a split, written when a child saved its geometry
//
// A node cell (with child cells) also has:
//    "c": array of child cells (at least two)
//
// A leaf cell (a pane, no child cells) also has:
//    "I": pane ID as %n (written, but ignored when read)
//    "l": index into the last panes list if visited and not the active pane
//    "a": true if the active pane
//    "i": pane index
//    "z": z-index, if a floating pane
#![forbid(unsafe_code)]

use std::cmp::Reverse;

use crate::*;

/// What a pane cell says about its pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutJsonLeaf {
    /// The pane ID. None if the cell has no pane (a layout that was read has none).
    pub id: Option<u32>,
    pub active: bool,
    /// The place in the list of the last panes; never set for the active pane.
    pub last: Option<u32>,
    pub index: u32,
    /// The z-index. A pane that has one is floating.
    pub zindex: Option<u32>,
}

impl LayoutJsonLeaf {
    /// Order key of the z-index: a pane that is not floating comes before all floating panes.
    pub fn zindex_key(&self) -> Reverse<u32> {
        Reverse(self.zindex.unwrap_or(u32::MAX))
    }
}

/// The tiled geometry that a floated cell saved ("s"): see `layout_saved`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutJsonSaved {
    pub sx: u32,
    pub sy: u32,
    pub xoff: i32,
    pub yoff: i32,
    pub generation: u32,
    pub previous: u32,
}

/// One cell of a JSON layout.
#[derive(Debug, PartialEq, Eq)]
pub struct LayoutJsonCell {
    pub type_: layout_type,
    pub sx: u32,
    pub sy: u32,
    pub xoff: i32,
    pub yoff: i32,
    pub saved: Option<LayoutJsonSaved>,
    /// The generation of the split of a node ("g").
    pub generation: Option<u32>,
    /// For a pane cell only.
    pub leaf: Option<LayoutJsonLeaf>,
    /// For a node cell only.
    pub children: Vec<LayoutJsonCell>,
}

/// The pane cells of a cell and below it, in the order they are written.
pub fn layout_json_leaves(cell: &LayoutJsonCell) -> Vec<LayoutJsonLeaf> {
    let mut leaves: Vec<_> = cell.leaf.into_iter().collect();
    for child in &cell.children {
        leaves.extend(layout_json_leaves(child));
    }
    leaves
}

/// Read a number field that must be in a range.
fn find_in_range(
    node: &JsonNode,
    key: &str,
    range: std::ops::RangeInclusive<i64>,
    what: &str,
) -> Result<i64, String> {
    let num = json_find_number(node, key)?;
    if !range.contains(&num) {
        return Err(format!("invalid {what} {num}"));
    }
    Ok(num)
}

/// Read the type of a cell.
fn parse_type(node: &JsonNode) -> Result<layout_type, String> {
    match json_find_string(node, "t")? {
        b"p" => Ok(layout_type::LAYOUT_WINDOWPANE),
        b"v" => Ok(layout_type::LAYOUT_TOPBOTTOM),
        b"h" => Ok(layout_type::LAYOUT_LEFTRIGHT),
        other => Err(format!(
            "unknown cell type \"{}\"",
            String::from_utf8_lossy(other)
        )),
    }
}

/// Read the size and the position of a cell: width, height, x and y.
fn parse_geometry(node: &JsonNode) -> Result<(u32, u32, i32, i32), String> {
    let size = i64::from(PANE_MINIMUM)..=i64::from(PANE_MAXIMUM);
    let position = -i64::from(WINDOW_MAXIMUM)..=i64::from(WINDOW_MAXIMUM);
    let sx = find_in_range(node, "w", size.clone(), "width")? as u32;
    let sy = find_in_range(node, "h", size, "height")? as u32;
    let xoff = find_in_range(node, "x", position.clone(), "x-offset")? as i32;
    let yoff = find_in_range(node, "y", position, "y-offset")? as i32;
    Ok((sx, sy, xoff, yoff))
}

/// Read the child cells of a node cell.
fn parse_children(node: &JsonNode) -> Result<Vec<LayoutJsonCell>, String> {
    let members = json_find_array(node, "c")?;
    if members.len() < 2 {
        return Err("nodes must have more than one child".to_string());
    }
    members.iter().map(parse_cell).collect()
}

/// Read a cell and the cells below it.
fn parse_cell(node: &JsonNode) -> Result<LayoutJsonCell, String> {
    let type_ = parse_type(node)?;
    let (sx, sy, xoff, yoff) = parse_geometry(node)?;
    let (leaf, children) = if type_ == layout_type::LAYOUT_WINDOWPANE {
        (Some(parse_leaf(node)?), Vec::new())
    } else {
        (None, parse_children(node)?)
    };
    let mut generation = None;
    if json_find(node, "g").is_some() {
        let num = json_find_number(node, "g")?;
        generation = Some(u32::try_from(num).map_err(|_| "invalid split generation".to_string())?);
    }
    let saved = parse_saved(node)?;
    Ok(LayoutJsonCell {
        type_,
        sx,
        sy,
        xoff,
        yoff,
        saved,
        generation,
        leaf,
        children,
    })
}

/// Read the saved tiled geometry of a cell, if it has one.
fn parse_saved(node: &JsonNode) -> Result<Option<LayoutJsonSaved>, String> {
    if json_find(node, "s").is_none() {
        return Ok(None);
    }
    let object = json_find_object(node, "s")?;
    let number = |key, min: i64, max: i64| -> Result<i64, String> {
        let num = json_find_number(object, key)?;
        if !(min..=max).contains(&num) {
            return Err("invalid saved tiled geometry".to_string());
        }
        Ok(num)
    };
    let (smin, smax) = (i64::from(PANE_MINIMUM), i64::from(PANE_MAXIMUM));
    let edge = i64::from(WINDOW_MAXIMUM);
    Ok(Some(LayoutJsonSaved {
        sx: number("w", smin, smax)? as u32,
        sy: number("h", smin, smax)? as u32,
        xoff: number("x", -edge, edge)? as i32,
        yoff: number("y", -edge, edge)? as i32,
        generation: number("g", 0, i64::from(u32::MAX))? as u32,
        previous: number("p", 0, i64::from(u32::MAX))? as u32,
    }))
}

/// Read what a pane cell says about its pane.
fn parse_leaf(node: &JsonNode) -> Result<LayoutJsonLeaf, String> {
    let index_max = i64::from(i32::MAX);

    if json_find(node, "c").is_some() {
        return Err("panes cannot have children".to_string());
    }
    let index = find_in_range(node, "i", 0..=index_max, "index")? as u32;

    // The last pane is not looked at for the active pane.
    let (mut active, mut last) = (false, None);
    if json_find(node, "a").is_some() {
        active = json_find_boolean(node, "a")?;
    } else if json_find(node, "l").is_some() {
        last = Some(find_in_range(node, "l", 0..=index_max, "last")? as u32);
    }

    let mut zindex = None;
    if json_find(node, "z").is_some() {
        zindex = Some(find_in_range(node, "z", 0..=index_max - 1, "floating zindex")? as u32);
    }

    Ok(LayoutJsonLeaf {
        id: None,
        active,
        last,
        index,
        zindex,
    })
}

/// Are two of the values the same?
fn has_duplicates(mut values: Vec<u32>) -> bool {
    values.sort_unstable();
    values.windows(2).any(|pair| pair[0] == pair[1])
}

/// Check that the panes do not share a pane index, a z-index or a place in the last panes.
fn check_indexes(leaves: &[LayoutJsonLeaf]) -> Result<(), &'static str> {
    if has_duplicates(leaves.iter().map(|leaf| leaf.index).collect()) {
        return Err("duplicate pane index");
    }
    if has_duplicates(leaves.iter().filter_map(|leaf| leaf.zindex).collect()) {
        return Err("duplicate pane z-index");
    }
    if has_duplicates(leaves.iter().filter_map(|leaf| leaf.last).collect()) {
        return Err("duplicate last pane index");
    }
    Ok(())
}

/// Read a layout string in the JSON format: the root cell, with the pane cells checked against each
/// other. The error is the cause text for the user.
pub fn layout_json_parse(input: &[u8]) -> Result<LayoutJsonCell, String> {
    // json_parse gives an object, so the top level is always one.
    let json = json_parse(input)?;

    let version = json_find_number(&json, "V")?;
    let root = parse_cell(json_find_object(&json, "L")?)?;

    if version != 2 {
        return Err("version mismatch".to_string());
    }
    let leaves = layout_json_leaves(&root);
    if leaves.iter().filter(|leaf| leaf.active).count() > 1 {
        return Err("more than one active pane".to_string());
    }
    check_indexes(&leaves)?;
    Ok(root)
}

/// Write a cell and the cells below it. None if the cell cannot be written: a node with no child
/// or a pane cell with no pane.
fn dump_cell(cell: &LayoutJsonCell, out: &mut String) -> Option<()> {
    let type_char = match cell.type_ {
        layout_type::LAYOUT_TOPBOTTOM => 'v',
        layout_type::LAYOUT_LEFTRIGHT => 'h',
        layout_type::LAYOUT_WINDOWPANE => 'p',
    };
    out.push_str(&format!(
        "{{\"t\":\"{type_char}\",\"w\":{},\"h\":{},\"x\":{},\"y\":{}",
        cell.sx, cell.sy, cell.xoff, cell.yoff
    ));
    if let Some(s) = cell.saved {
        out.push_str(&format!(
            ",\"s\":{{\"w\":{},\"h\":{},\"x\":{},\"y\":{},\"g\":{},\"p\":{}}}",
            s.sx, s.sy, s.xoff, s.yoff, s.generation, s.previous
        ));
    }
    if let Some(generation) = cell.generation {
        out.push_str(&format!(",\"g\":{generation}"));
    }

    if cell.type_ == layout_type::LAYOUT_WINDOWPANE {
        dump_leaf(cell.leaf.as_ref()?, out)?;
    } else {
        dump_children(&cell.children, out)?;
    }
    out.push('}');
    Some(())
}

/// Write what a pane cell says about its pane. None if the cell has no pane.
fn dump_leaf(leaf: &LayoutJsonLeaf, out: &mut String) -> Option<()> {
    let id = leaf.id?;
    if leaf.active {
        out.push_str(",\"a\":true");
    } else if let Some(last) = leaf.last {
        out.push_str(&format!(",\"l\":{last}"));
    }
    out.push_str(&format!(",\"i\":{}", leaf.index));
    if let Some(zindex) = leaf.zindex {
        out.push_str(&format!(",\"z\":{zindex}"));
    }
    out.push_str(&format!(",\"I\":\"%{id}\""));
    Some(())
}

/// Write the child cells of a node cell. None if it has no child.
fn dump_children(children: &[LayoutJsonCell], out: &mut String) -> Option<()> {
    if children.is_empty() {
        return None;
    }
    out.push_str(",\"c\":[");
    for (n, child) in children.iter().enumerate() {
        if n != 0 {
            out.push(',');
        }
        dump_cell(child, out)?;
    }
    out.push(']');
    Some(())
}

/// Write a layout string in the JSON format. None if the root cannot be written.
pub fn layout_json_dump(root: &LayoutJsonCell) -> Option<String> {
    let mut out = String::new();
    dump_cell(root, &mut out)?;
    Some(format!("{{\"V\":2,\"L\":{out}}}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINGLE: &str =
        r#"{"V":2,"L":{"t":"p","w":80,"h":24,"x":0,"y":0,"a":true,"i":0,"I":"%0"}}"#;

    fn leaf(index: u32) -> LayoutJsonLeaf {
        LayoutJsonLeaf {
            id: None,
            active: false,
            last: None,
            index,
            zindex: None,
        }
    }

    fn pane(sx: u32, sy: u32, xoff: i32, yoff: i32, leaf: LayoutJsonLeaf) -> LayoutJsonCell {
        LayoutJsonCell {
            type_: layout_type::LAYOUT_WINDOWPANE,
            sx,
            sy,
            xoff,
            yoff,
            saved: None,
            generation: None,
            leaf: Some(leaf),
            children: Vec::new(),
        }
    }

    fn node(type_: layout_type, sx: u32, sy: u32, children: Vec<LayoutJsonCell>) -> LayoutJsonCell {
        LayoutJsonCell {
            type_,
            sx,
            sy,
            xoff: 0,
            yoff: 0,
            saved: None,
            generation: None,
            leaf: None,
            children,
        }
    }

    fn err(input: &str) -> String {
        layout_json_parse(input.as_bytes()).expect_err("input is accepted")
    }

    // A layout of two panes in a row, with the fields of the second pane given by the caller.
    fn two(first: &str, second: &str) -> String {
        format!(
            r#"{{"V":2,"L":{{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{{"t":"p","w":40,"h":24,"x":0,"y":0,{first}}},{{"t":"p","w":40,"h":24,"x":41,"y":0,{second}}}]}}}}"#
        )
    }

    // A pane cell that has the given fields instead of the whole cell.
    fn one_pane(fields: &str) -> String {
        format!(r#"{{"V":2,"L":{{"t":"p","w":80,"h":24,"x":0,"y":0{fields}}}}}"#)
    }

    #[test]
    fn reads_a_single_pane() {
        let root = layout_json_parse(SINGLE.as_bytes()).unwrap();
        let expected = pane(
            80,
            24,
            0,
            0,
            LayoutJsonLeaf {
                active: true,
                ..leaf(0)
            },
        );
        assert_eq!(root, expected);
    }

    #[test]
    fn reads_nested_nodes_and_every_pane_field() {
        let input = r#"{"V":2,"L":{"t":"v","w":80,"h":24,"x":0,"y":0,"c":[
            {"t":"h","w":80,"h":11,"x":0,"y":0,"c":[
                {"t":"p","w":40,"h":11,"x":0,"y":0,"i":2,"l":1,"I":"%7"},
                {"t":"p","w":39,"h":11,"x":41,"y":0,"i":0,"a":true}]},
            {"t":"p","w":80,"h":12,"x":0,"y":12,"i":1},
            {"t":"p","w":9,"h":4,"x":-3,"y":5,"i":3,"z":0,"l":4}]}}"#;
        let root = layout_json_parse(input.as_bytes()).unwrap();

        assert_eq!(root.type_, layout_type::LAYOUT_TOPBOTTOM);
        assert_eq!((root.sx, root.sy, root.leaf), (80, 24, None));
        assert_eq!(root.children.len(), 3);
        let row = &root.children[0];
        assert_eq!(row.type_, layout_type::LAYOUT_LEFTRIGHT);
        assert_eq!(
            row.children[0],
            pane(
                40,
                11,
                0,
                0,
                LayoutJsonLeaf {
                    last: Some(1),
                    ..leaf(2)
                }
            )
        );
        assert_eq!(
            row.children[1],
            pane(
                39,
                11,
                41,
                0,
                LayoutJsonLeaf {
                    active: true,
                    ..leaf(0)
                }
            )
        );
        assert_eq!(root.children[1], pane(80, 12, 0, 12, leaf(1)));
        // A floating pane, and an "l" next to a "z" is read.
        assert_eq!(
            root.children[2],
            pane(
                9,
                4,
                -3,
                5,
                LayoutJsonLeaf {
                    last: Some(4),
                    zindex: Some(0),
                    ..leaf(3)
                }
            )
        );
        let leaves = layout_json_leaves(&root);
        assert_eq!(
            leaves.iter().map(|l| l.index).collect::<Vec<_>>(),
            [2, 0, 1, 3]
        );
    }

    #[test]
    fn active_wins_over_last_and_the_pane_id_is_ignored() {
        let root =
            layout_json_parse(one_pane(r#","i":0,"a":false,"l":3,"I":5"#).as_bytes()).unwrap();
        assert_eq!(root.leaf, Some(leaf(0)));
        let root = layout_json_parse(one_pane(r#","i":0,"a":true,"l":"x""#).as_bytes()).unwrap();
        assert_eq!(
            root.leaf,
            Some(LayoutJsonLeaf {
                active: true,
                ..leaf(0)
            })
        );
    }

    #[test]
    fn json_errors_come_from_the_parser() {
        assert_eq!(err(""), "empty input");
        assert_eq!(err("{"), json_parse(b"{").unwrap_err());
        assert_eq!(err("{\"V\":2"), json_parse(b"{\"V\":2").unwrap_err());
    }

    #[test]
    fn top_level_errors() {
        assert_eq!(err("{}"), "key \"V\" not found");
        assert_eq!(err(r#"{"V":"2"}"#), "key \"V\" expected a number");
        assert_eq!(err(r#"{"V":2}"#), "key \"L\" not found");
        assert_eq!(err(r#"{"V":2,"L":[]}"#), "key \"L\" expected an object");
        // The cells are read before the version is looked at.
        assert_eq!(err(r#"{"V":3,"L":{}}"#), "key \"t\" not found");
        assert_eq!(
            err(&SINGLE.replace("\"V\":2", "\"V\":1")),
            "version mismatch"
        );
        assert_eq!(
            err(&SINGLE.replace("\"V\":2", "\"V\":-2")),
            "version mismatch"
        );
    }

    #[test]
    fn cell_errors_in_reading_order() {
        let cell = |fields: &str| format!(r#"{{"V":2,"L":{{{fields}}}}}"#);
        assert_eq!(err(&cell("")), "key \"t\" not found");
        assert_eq!(err(&cell(r#""t":1"#)), "key \"t\" expected a string");
        assert_eq!(err(&cell(r#""t":"x""#)), "unknown cell type \"x\"");
        assert_eq!(err(&cell(r#""t":"pp""#)), "unknown cell type \"pp\"");
        assert_eq!(err(&cell(r#""t":"p""#)), "key \"w\" not found");
        assert_eq!(err(&cell(r#""t":"p","w":0"#)), "invalid width 0");
        assert_eq!(err(&cell(r#""t":"p","w":10001"#)), "invalid width 10001");
        assert_eq!(err(&cell(r#""t":"p","w":1"#)), "key \"h\" not found");
        assert_eq!(err(&cell(r#""t":"p","w":1,"h":-5"#)), "invalid height -5");
        assert_eq!(
            err(&cell(r#""t":"p","w":1,"h":10000"#)),
            "key \"x\" not found"
        );
        assert_eq!(
            err(&cell(r#""t":"p","w":1,"h":1,"x":10001"#)),
            "invalid x-offset 10001"
        );
        assert_eq!(
            err(&cell(r#""t":"p","w":1,"h":1,"x":-10001"#)),
            "invalid x-offset -10001"
        );
        assert_eq!(
            err(&cell(r#""t":"p","w":1,"h":1,"x":-10000"#)),
            "key \"y\" not found"
        );
        assert_eq!(
            err(&cell(r#""t":"p","w":1,"h":1,"x":0,"y":-10001"#)),
            "invalid y-offset -10001"
        );
        assert_eq!(
            err(&cell(r#""t":"p","w":1,"h":1,"x":0,"y":10000"#)),
            "key \"i\" not found"
        );
        let number = "9223372036854775807";
        assert_eq!(
            err(&cell(&format!(r#""t":"p","w":{number},"h":1,"x":0,"y":0"#))),
            format!("invalid width {number}")
        );
    }

    #[test]
    fn pane_field_errors() {
        assert_eq!(err(&one_pane(r#","c":[]"#)), "panes cannot have children");
        assert_eq!(
            err(&one_pane(r#","c":1,"i":0"#)),
            "panes cannot have children"
        );
        assert_eq!(err(&one_pane(r#","i":-1"#)), "invalid index -1");
        assert_eq!(
            err(&one_pane(r#","i":2147483648"#)),
            "invalid index 2147483648"
        );
        assert_eq!(err(&one_pane(r#","i":"0""#)), "key \"i\" expected a number");
        assert_eq!(
            err(&one_pane(r#","i":0,"a":1"#)),
            "key \"a\" expected a boolean"
        );
        assert_eq!(err(&one_pane(r#","i":0,"l":-1"#)), "invalid last -1");
        assert_eq!(
            err(&one_pane(r#","i":0,"l":2147483648"#)),
            "invalid last 2147483648"
        );
        assert_eq!(
            err(&one_pane(r#","i":0,"z":-1"#)),
            "invalid floating zindex -1"
        );
        assert_eq!(
            err(&one_pane(r#","i":0,"z":2147483647"#)),
            "invalid floating zindex 2147483647"
        );
        assert_eq!(
            err(&one_pane(r#","i":0,"z":true"#)),
            "key \"z\" expected a number"
        );
        // The largest values are fine.
        let root = layout_json_parse(
            one_pane(r#","i":2147483647,"l":2147483647,"z":2147483646"#).as_bytes(),
        );
        let leaf = root.unwrap().leaf.unwrap();
        assert_eq!(
            (leaf.index, leaf.last, leaf.zindex),
            (2147483647, Some(2147483647), Some(2147483646))
        );
    }

    #[test]
    fn node_errors() {
        let node = |fields: &str| {
            format!(r#"{{"V":2,"L":{{"t":"h","w":80,"h":24,"x":0,"y":0{fields}}}}}"#)
        };
        assert_eq!(err(&node("")), "key \"c\" not found");
        assert_eq!(err(&node(r#","c":{}"#)), "key \"c\" expected an array");
        assert_eq!(
            err(&node(r#","c":[]"#)),
            "nodes must have more than one child"
        );
        let one = r#"{"t":"p","w":1,"h":1,"x":0,"y":0,"i":0}"#;
        assert_eq!(
            err(&node(&format!(r#","c":[{one}]"#))),
            "nodes must have more than one child"
        );
        // An error in a child cell, also in the second one.
        assert_eq!(
            err(&node(&format!(r#","c":[{one},{{}}]"#))),
            "key \"t\" not found"
        );
        assert_eq!(
            err(&node(&format!(r#","c":[{{}},{one}]"#))),
            "key \"t\" not found"
        );
    }

    #[test]
    fn indexes_must_differ() {
        assert!(layout_json_parse(two(r#""i":0"#, r#""i":1"#).as_bytes()).is_ok());
        assert_eq!(err(&two(r#""i":1"#, r#""i":1"#)), "duplicate pane index");
        assert_eq!(
            err(&two(r#""i":0,"z":4"#, r#""i":1,"z":4"#)),
            "duplicate pane z-index"
        );
        assert_eq!(
            err(&two(r#""i":0,"l":2"#, r#""i":1,"l":2"#)),
            "duplicate last pane index"
        );
        assert_eq!(
            err(&two(r#""i":0,"l":2,"z":1"#, r#""i":0,"l":2,"z":1"#)),
            "duplicate pane index"
        );
        assert_eq!(
            err(&two(r#""i":0,"l":2,"z":1"#, r#""i":1,"l":2,"z":1"#)),
            "duplicate pane z-index"
        );
        // Panes that are not floating, or have no last index, do not clash.
        assert!(
            layout_json_parse(two(r#""i":0,"l":3,"z":1"#, r#""i":1,"z":0"#).as_bytes()).is_ok()
        );
        assert!(layout_json_parse(two(r#""i":0,"a":true"#, r#""i":1,"l":0"#).as_bytes()).is_ok());
        // An "l" that is not read for an active pane does not clash.
        assert!(
            layout_json_parse(two(r#""i":0,"a":true,"l":1"#, r#""i":1,"l":1"#).as_bytes()).is_ok()
        );
    }

    #[test]
    fn one_active_pane_at_most() {
        assert!(
            layout_json_parse(two(r#""i":0,"a":true"#, r#""i":1,"a":false"#).as_bytes()).is_ok()
        );
        assert!(layout_json_parse(two(r#""i":0"#, r#""i":1"#).as_bytes()).is_ok());
        assert_eq!(
            err(&two(r#""i":0,"a":true"#, r#""i":1,"a":true"#)),
            "more than one active pane"
        );
    }

    #[test]
    fn zindex_key_puts_tiled_panes_first() {
        let mut leaves = [
            LayoutJsonLeaf {
                zindex: Some(1),
                ..leaf(0)
            },
            leaf(1),
            LayoutJsonLeaf {
                zindex: Some(3),
                ..leaf(2)
            },
            LayoutJsonLeaf {
                zindex: Some(0),
                ..leaf(3)
            },
        ];
        leaves.sort_by_key(LayoutJsonLeaf::zindex_key);
        assert_eq!(leaves.map(|l| l.index), [1, 2, 0, 3]);
    }

    fn id(n: u32, leaf: LayoutJsonLeaf) -> LayoutJsonLeaf {
        LayoutJsonLeaf {
            id: Some(n),
            ..leaf
        }
    }

    #[test]
    fn writes_a_single_pane() {
        let root = pane(
            80,
            24,
            0,
            0,
            id(
                0,
                LayoutJsonLeaf {
                    active: true,
                    ..leaf(0)
                },
            ),
        );
        assert_eq!(layout_json_dump(&root).as_deref(), Some(SINGLE));
    }

    #[test]
    fn writes_nodes_and_pane_fields() {
        let root = node(
            layout_type::LAYOUT_TOPBOTTOM,
            80,
            24,
            vec![
                node(
                    layout_type::LAYOUT_LEFTRIGHT,
                    80,
                    11,
                    vec![
                        pane(
                            40,
                            11,
                            0,
                            0,
                            id(
                                7,
                                LayoutJsonLeaf {
                                    last: Some(1),
                                    ..leaf(2)
                                },
                            ),
                        ),
                        pane(
                            39,
                            11,
                            41,
                            0,
                            id(
                                3,
                                LayoutJsonLeaf {
                                    active: true,
                                    ..leaf(0)
                                },
                            ),
                        ),
                    ],
                ),
                // Both "a" and "l" given: only "a" is written.
                pane(
                    80,
                    12,
                    0,
                    12,
                    id(
                        4,
                        LayoutJsonLeaf {
                            active: true,
                            last: Some(2),
                            ..leaf(1)
                        },
                    ),
                ),
                pane(
                    9,
                    4,
                    -3,
                    5,
                    id(
                        12,
                        LayoutJsonLeaf {
                            zindex: Some(0),
                            ..leaf(3)
                        },
                    ),
                ),
            ],
        );
        let expected = concat!(
            r#"{"V":2,"L":{"t":"v","w":80,"h":24,"x":0,"y":0,"c":["#,
            r#"{"t":"h","w":80,"h":11,"x":0,"y":0,"c":["#,
            r#"{"t":"p","w":40,"h":11,"x":0,"y":0,"l":1,"i":2,"I":"%7"},"#,
            r#"{"t":"p","w":39,"h":11,"x":41,"y":0,"a":true,"i":0,"I":"%3"}]},"#,
            r#"{"t":"p","w":80,"h":12,"x":0,"y":12,"a":true,"i":1,"I":"%4"},"#,
            r#"{"t":"p","w":9,"h":4,"x":-3,"y":5,"i":3,"z":0,"I":"%12"}]}}"#
        );
        assert_eq!(layout_json_dump(&root).as_deref(), Some(expected));
    }

    #[test]
    fn does_not_write_what_has_no_pane_or_no_child() {
        assert_eq!(layout_json_dump(&pane(80, 24, 0, 0, leaf(0))), None);
        let mut no_leaf = pane(80, 24, 0, 0, leaf(0));
        no_leaf.leaf = None;
        assert_eq!(layout_json_dump(&no_leaf), None);
        assert_eq!(
            layout_json_dump(&node(layout_type::LAYOUT_LEFTRIGHT, 80, 24, Vec::new())),
            None
        );
        // A cell that cannot be written spoils the layout, wherever it is.
        let good = pane(40, 24, 0, 0, id(0, leaf(0)));
        let bad = pane(39, 24, 41, 0, leaf(1));
        assert_eq!(
            layout_json_dump(&node(
                layout_type::LAYOUT_LEFTRIGHT,
                80,
                24,
                vec![good, bad]
            )),
            None
        );
    }

    #[test]
    fn what_is_written_can_be_read_back() {
        let root = node(
            layout_type::LAYOUT_LEFTRIGHT,
            81,
            24,
            vec![
                pane(
                    40,
                    24,
                    0,
                    0,
                    id(
                        0,
                        LayoutJsonLeaf {
                            last: Some(0),
                            ..leaf(1)
                        },
                    ),
                ),
                node(
                    layout_type::LAYOUT_TOPBOTTOM,
                    40,
                    24,
                    vec![
                        pane(
                            40,
                            11,
                            41,
                            0,
                            id(
                                2,
                                LayoutJsonLeaf {
                                    active: true,
                                    ..leaf(0)
                                },
                            ),
                        ),
                        pane(
                            40,
                            12,
                            41,
                            12,
                            id(
                                5,
                                LayoutJsonLeaf {
                                    zindex: Some(2),
                                    ..leaf(2)
                                },
                            ),
                        ),
                    ],
                ),
            ],
        );
        let text = layout_json_dump(&root).unwrap();
        let back = layout_json_parse(text.as_bytes()).unwrap();
        // The pane IDs are not read back.
        assert_eq!(layout_json_dump(&back), None);
        let ids: Vec<_> = layout_json_leaves(&root)
            .into_iter()
            .map(|l| LayoutJsonLeaf { id: None, ..l })
            .collect();
        assert_eq!(layout_json_leaves(&back), ids);
        assert_eq!(back.children.len(), 2);
        assert_eq!(back.children[1].children[1].leaf.unwrap().zindex, Some(2));
    }
}
