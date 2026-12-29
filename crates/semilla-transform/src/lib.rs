//! The check of an intent file in the tree form: a list of transformations of the old syntax
//! tree. The check applies the file to the old tree and compares the result with the new tree.
//! See `README.md` for the grammar and the rules, and `GUIDE.md` for the writer.

mod addfile;
mod addsite;
mod admission;
mod bindings;
mod bulk;
mod carried;
mod chain;
mod check;
mod coarse;
mod commentlines;
mod conditionparse;
mod conditions;
mod control;
mod convert;
mod dataedit;
mod datafile;
mod datalines;
mod datapaths;
mod depth;
mod docs;
mod edits;
mod elems;
mod equalforms;
mod eval;
mod extract;
mod filemoves;
mod files;
mod flowforms;
mod held;
mod holders;
mod holeforms;
mod holes;
mod imagefate;
mod imagemap;
mod inlet;
mod inside;
mod intent;
mod into;
mod inventory;
mod keptcomment;
mod keptdocs;
mod keptforms;
mod layout;
mod letx;
mod lex;
mod macrosites;
mod mapcount;
mod mapping;
mod methodflow;
mod modes;
mod modfile;
mod moveforms;
mod named;
mod narrow;
mod neighbors;
mod nodes;
mod offsets;
mod ops;
mod originprops;
mod origins;
mod pairimports;
mod pairlines;
mod pairlist;
mod pairs;
mod pairtext;
mod pattern;
mod place;
mod refine;
mod refineround;
mod refinerun;
mod regions;
mod relocate;
mod renames;
mod restate;
mod review;
mod reviewselect;
mod scope;
mod set;
mod setcompare;
mod shown;
mod similar;
mod sitepairs;
mod slots;
mod source;
mod splitrun;
mod stated;
mod stmttokens;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_attr;
#[cfg(test)]
mod tests_cover;
#[cfg(test)]
mod tests_docs;
#[cfg(test)]
mod tests_forms;
#[cfg(test)]
mod tests_images;
#[cfg(test)]
mod tests_map;
#[cfg(test)]
mod tests_mapping;
#[cfg(test)]
mod tests_more;
#[cfg(test)]
mod tests_mutants;
#[cfg(test)]
mod tests_named;
#[cfg(test)]
mod tests_order;
#[cfg(test)]
mod tests_pairs;
#[cfg(test)]
mod tests_part10;
#[cfg(test)]
mod tests_part11;
#[cfg(test)]
mod tests_part12;
#[cfg(test)]
mod tests_part13;
#[cfg(test)]
mod tests_part13b;
#[cfg(test)]
mod tests_part14;
#[cfg(test)]
mod tests_part15;
#[cfg(test)]
mod tests_part16;
#[cfg(test)]
mod tests_part17;
#[cfg(test)]
mod tests_part18;
#[cfg(test)]
mod tests_part19;
#[cfg(test)]
mod tests_part20;
#[cfg(test)]
mod tests_part21;
#[cfg(test)]
mod tests_part22;
#[cfg(test)]
mod tests_part23;
#[cfg(test)]
mod tests_part24;
#[cfg(test)]
mod tests_part25;
#[cfg(test)]
mod tests_part26;
#[cfg(test)]
mod tests_part27;
#[cfg(test)]
mod tests_part28;
#[cfg(test)]
mod tests_part29;
#[cfg(test)]
mod tests_part30;
#[cfg(test)]
mod tests_part31;
#[cfg(test)]
mod tests_part32;
#[cfg(test)]
mod tests_part33;
#[cfg(test)]
mod tests_part34;
#[cfg(test)]
mod tests_part35;
#[cfg(test)]
mod tests_part36;
#[cfg(test)]
mod tests_part38;
#[cfg(test)]
mod tests_part5b;
#[cfg(test)]
mod tests_part5c;
#[cfg(test)]
mod tests_part5d;
#[cfg(test)]
mod tests_part5e;
#[cfg(test)]
mod tests_part5f;
#[cfg(test)]
mod tests_part5g;
#[cfg(test)]
mod tests_part5h;
#[cfg(test)]
mod tests_part5i;
#[cfg(test)]
mod tests_part5j;
#[cfg(test)]
mod tests_part5k;
#[cfg(test)]
mod tests_part5l;
#[cfg(test)]
mod tests_part5m;
#[cfg(test)]
mod tests_part5n;
#[cfg(test)]
mod tests_part7;
#[cfg(test)]
mod tests_part9;
#[cfg(test)]
mod tests_place;
#[cfg(test)]
mod tests_relations;
#[cfg(test)]
mod tests_review;
#[cfg(test)]
mod tests_review2;
#[cfg(test)]
mod tests_review3;
#[cfg(test)]
mod tests_set;
#[cfg(test)]
mod tests_view37;
mod textdiff;
mod texts;
mod tokparts;
mod trace;
mod treealign;
mod treetext;
mod usegroup;
mod viewacross;
mod viewalso;
mod viewcarry;
mod viewcover;
mod viewdata;
mod viewflags;
mod viewfold;
mod viewhead;
mod viewlines;
mod viewmove;
mod vieworder;
mod viewplan;
mod viewprops;
mod viewsink;
mod viewstmts;
mod viewtable;
mod viewtext;
mod viewunit;
mod visowner;
mod warnings;

pub use control::ControlFlow;
pub use convert::{Converted, IntentSize, TRIAL_SECONDS};
pub use files::Files;
pub use holes::HoleOverChange;
pub use imagemap::{Fate, Node, NodeKind, NodeMap, Origin};
pub use mapcount::MapCount;
pub use mapping::{Inventoried, Mapping, Verdict};
pub use originprops::OriginProperties;
pub use origins::{Carrier, RangeOrigin, Token, TokenFate, TokenOrigin};
pub use pairlines::{LineKind, PairLine};
pub use pairlist::{Pair, Place, Statement};
pub use pairs::Kind as PairKind;
pub use restate::{Restated, TextEdit};
pub use reviewselect::ReviewOptions;
pub use set::{RowResult, SetList, SetOptions, SetRow, Split, Warnings};
pub use setcompare::{Compared, SetCompare};
pub use similar::{CLASSES, Candidate, Measure, Similar};
pub use viewcover::{SideLine, ViewLines};
pub use viewdata::{
    LineSide, PlaceKind, ReviewBlock, ReviewData, ReviewLine, ReviewOutline, ReviewPlace, ReviewStatement, ReviewStep, ReviewSubstep, view_escape,
};
pub use viewfold::ViewFold;
pub use viewprops::ViewPlaces;
pub use warnings::{Warning, WarningState};

/// The guide for a writer of an intent file in the tree form.
pub const GUIDE: &str = include_str!("../GUIDE.md");

mod notecomment;
mod notedata;
mod notenames;
mod noteruns;
mod notes;
mod notesteps;
mod notetexts;
mod notetransfer;
#[cfg(test)]
mod tests_part39;
#[cfg(test)]
mod tests_part40;
#[cfg(test)]
mod tests_part41;
#[cfg(test)]
mod tests_part42;
#[cfg(test)]
mod tests_part43;
#[cfg(test)]
mod tests_part43b;
#[cfg(test)]
mod tests_part44;
#[cfg(test)]
mod tests_part44b;
#[cfg(test)]
mod tests_part44c;
#[cfg(test)]
mod tests_part44d;
#[cfg(test)]
mod tests_part44e;
#[cfg(test)]
mod tests_part45;
#[cfg(test)]
mod tests_part45b;
#[cfg(test)]
mod tests_part45c;
#[cfg(test)]
mod tests_part45d;
#[cfg(test)]
mod tests_part45e;
#[cfg(test)]
mod tests_part46;
#[cfg(test)]
mod tests_part46b;
#[cfg(test)]
mod tests_part46c;
#[cfg(test)]
mod tests_part47a;
#[cfg(test)]
mod tests_part47b;
#[cfg(test)]
mod tests_part47c;
#[cfg(test)]
mod tests_part48a;
#[cfg(test)]
mod tests_part48b;
#[cfg(test)]
mod tests_part49a;
#[cfg(test)]
mod tests_part49b;
#[cfg(test)]
mod tests_part49c;
#[cfg(test)]
mod tests_part49d;
#[cfg(test)]
mod tests_part49e;
#[cfg(test)]
mod tests_part49f;
#[cfg(test)]
mod tests_part49h;
pub use keptforms::NOTE_TRIALS;
pub use notes::{Note, NoteRule};
pub use refinerun::{RefineRun, Refined};

#[cfg(test)]
mod tests_imports;

#[cfg(test)]
mod tests_conditions;

#[cfg(test)]
mod tests_control;

#[cfg(test)]
mod tests_methodflow;

#[cfg(test)]
mod tests_lang;
#[cfg(test)]
mod tests_lang_flow;
#[cfg(test)]
mod tests_lang_view;
