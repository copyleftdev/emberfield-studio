//! What the workbench shows and why. Pure functions over typed values: the same code decides a
//! cell's text in the grid, the inspector and an export, so the three cannot disagree.

#![forbid(unsafe_code)]

pub mod builder;
pub mod bulk;
pub mod columns;
pub mod display;
pub mod draft;
pub mod entry;
pub mod index;
pub mod inspect;
pub mod links;
pub mod sdk;
