//! Bounded Manchester rendering of structural OWL values.

mod api;
mod error;
mod expression;
mod fact;
mod layout;
mod renderer;

pub use api::{render_class_expression, render_data_range, render_individual_fact};
pub use error::{RenderError, RenderLimits};
pub(crate) use layout::{Group, Layout};
pub(crate) use renderer::{Context, Renderer, is_bare_boolean};
