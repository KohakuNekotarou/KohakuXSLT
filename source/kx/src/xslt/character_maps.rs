//! xsl:character-map (XSLT 3.0 section 26.1): the character maps a stylesheet declares, each expanded into its
//! mappings for the serializer's use-character-maps - the mappings of the maps its use-character-maps names,
//! depth-first in their order, then its own xsl:output-character children; of two mappings of a character, the
//! later one counts.

use std::collections::HashMap;

use super::XSLT_NAMESPACE;
use super::compile::{Compiler, child_nodes, static_error};
use super::modules::Decl;
use crate::core::error::XPathError;
use crate::core::xmlchars;
use crate::tree::NodeKind;

/// The character maps by expanded name (namespace URI, local name): each one's mappings, one for a character.
pub(crate) type CharacterMaps = HashMap<(String, String), Vec<(char, String)>>;

/// An xsl:character-map declaration as read: its import precedence, the maps it uses, its own mappings.
struct MapDecl {
    precedence: u32,
    uses: Vec<(String, String)>,
    own: Vec<(char, String)>,
}

impl Compiler {
    /// The character maps of the xsl:character-map declarations decls (section 26.1), expanded: of the declarations
    /// of a name, the one of the highest import precedence (XTSE1580 for two there); XTSE1590 for a name a
    /// use-character-maps gives that no map has, XTSE1600 for a map that uses itself, directly or not.
    pub(super) fn character_maps_of(&mut self, decls: &[Decl]) -> Result<CharacterMaps, XPathError> {
        let mut read: Vec<((String, String), MapDecl)> = Vec::new();
        for d in decls {
            self.enter(d.module);
            read.push(self.character_map(d.element, d.precedence)?);
        }
        // Each name's winner, and whether another declaration has its precedence.
        let mut chosen: HashMap<(String, String), (usize, bool)> = HashMap::new();
        for (i, (name, decl)) in read.iter().enumerate() {
            match chosen.get_mut(name) {
                None => {
                    chosen.insert(name.clone(), (i, false));
                }
                Some((winner, tie)) => {
                    let best = read[*winner].1.precedence;
                    if decl.precedence > best {
                        (*winner, *tie) = (i, false);
                    } else if decl.precedence == best {
                        *tie = true;
                    }
                }
            }
        }
        if let Some((name, _)) = chosen.iter().find(|(_, (_, tie))| *tie) {
            return Err(static_error("XTSE1580", format!("two character maps of one import precedence are named {}", name.1)));
        }
        for (_, decl) in &read {
            if let Some(name) = decl.uses.iter().find(|n| !chosen.contains_key(*n)) {
                return Err(static_error("XTSE1590", format!("there is no character map named {}", name.1)));
            }
        }
        let winners: HashMap<&(String, String), &MapDecl> = chosen.iter().map(|(name, (i, _))| (name, &read[*i].1)).collect();
        let mut maps = CharacterMaps::new();
        for name in winners.keys() {
            expand(name, &winners, &mut maps, &mut Vec::new())?;
        }
        Ok(maps)
    }

    /// The xsl:character-map e: its name, and what it says (XTSE0010 for content other than xsl:output-character
    /// elements with a character and a string; XTSE0020 for a character that is not one character).
    fn character_map(&self, e: u32, precedence: u32) -> Result<((String, String), MapDecl), XPathError> {
        let name = self.required_name(e)?;
        let uses = match self.attribute(e, "use-character-maps") {
            Some(value) => self.character_map_names(e, value)?,
            None => Vec::new(),
        };
        let mut own = Vec::new();
        for child in child_nodes(&self.doc, e) {
            if self.doc.kind_of(child) != NodeKind::Element || self.excluded[self.module].contains(&child) {
                continue;
            }
            if self.name(child) != (XSLT_NAMESPACE, "output-character") {
                return Err(static_error("XTSE0010", "xsl:character-map holds only xsl:output-character elements"));
            }
            let (Some(character), Some(string)) = (self.attribute(child, "character"), self.attribute(child, "string")) else {
                return Err(static_error("XTSE0010", "xsl:output-character needs a character attribute and a string attribute"));
            };
            let mut chars = character.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return Err(static_error("XTSE0020", format!("character=\"{character}\" is not one character")));
            };
            own.push((c, string.to_owned()));
        }
        Ok(((name.uri, name.local), MapDecl { precedence, uses, own }))
    }

    /// The expanded names a use-character-maps value on e gives.
    fn character_map_names(&self, e: u32, value: &str) -> Result<Vec<(String, String)>, XPathError> {
        value.split(xmlchars::is_whitespace).filter(|n| !n.is_empty()).map(|n| self.qname(e, n).map(|q| (q.uri, q.local))).collect()
    }

    /// The mappings of the maps a use-character-maps value on e names, in its order (XTSE1590 for a name no map has).
    pub(super) fn used_character_maps(&self, e: u32, value: &str) -> Result<Vec<(char, String)>, XPathError> {
        let mut mappings = Vec::new();
        for name in self.character_map_names(e, value)? {
            let map = self.character_maps.get(&name).ok_or_else(|| static_error("XTSE1590", format!("there is no character map named {}", name.1)))?;
            mappings.extend(map.iter().cloned());
        }
        Ok(mappings)
    }
}

/// The map name expanded into maps, the maps it uses first; path: the maps being expanded (XTSE1600 for one of them
/// met again).
fn expand(name: &(String, String), winners: &HashMap<&(String, String), &MapDecl>, maps: &mut CharacterMaps, path: &mut Vec<(String, String)>) -> Result<(), XPathError> {
    if maps.contains_key(name) {
        return Ok(());
    }
    if path.contains(name) {
        return Err(static_error("XTSE1600", format!("the character map {} uses itself", name.1)));
    }
    let Some(decl) = winners.get(name) else {
        return Err(static_error("XTSE1590", format!("there is no character map named {}", name.1)));
    };
    path.push(name.clone());
    let mut mappings = Vec::new();
    for used in &decl.uses {
        expand(used, winners, maps, path)?;
        mappings.extend(maps.get(used).into_iter().flatten().cloned());
    }
    mappings.extend(decl.own.iter().cloned());
    path.pop();
    maps.insert(name.clone(), last_wins(mappings));
    Ok(())
}

/// mappings with one for a character: its last.
fn last_wins(mappings: Vec<(char, String)>) -> Vec<(char, String)> {
    let mut at: HashMap<char, usize> = HashMap::new();
    let mut out: Vec<(char, String)> = Vec::new();
    for (c, s) in mappings {
        match at.get(&c) {
            Some(&i) => out[i].1 = s,
            None => {
                at.insert(c, out.len());
                out.push((c, s));
            }
        }
    }
    out
}
