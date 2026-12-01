// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::*;

const PROMPT_TYPE_STRINGS: [&str; PROMPT_NTYPES as usize] = ["command", "search"];

/// Return the type of the prompt as an enum.
pub fn prompt_type(type_: &str) -> prompt_type {
    PROMPT_TYPE_STRINGS
        .iter()
        .position(|&s| s == type_)
        .and_then(|i| prompt_type::try_from(i as u32).ok())
        .unwrap_or(prompt_type::PROMPT_TYPE_INVALID)
}

/// The name of the type of a prompt.
pub fn prompt_type_string(type_: prompt_type) -> &'static str {
    PROMPT_TYPE_STRINGS
        .get(type_ as usize)
        .copied()
        .unwrap_or("invalid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_types_are_command_and_search() {
        assert_eq!(prompt_type("command"), prompt_type::PROMPT_TYPE_COMMAND);
        assert_eq!(prompt_type("search"), prompt_type::PROMPT_TYPE_SEARCH);
        for s in ["target", "window-target", "", "Command", "invalid"] {
            assert_eq!(prompt_type(s), prompt_type::PROMPT_TYPE_INVALID, "{s}");
        }
        assert_eq!(prompt_type_string(prompt_type::PROMPT_TYPE_SEARCH), "search");
        assert_eq!(prompt_type_string(prompt_type::PROMPT_TYPE_INVALID), "invalid");
    }
}
