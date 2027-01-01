//! Cœur d'IamApi : toute la logique, sans interface graphique.

pub mod convert;
pub mod cookies;
pub mod error;
pub mod external;
pub mod files;
pub mod i18n;
mod json;
pub mod model;
pub mod net;
pub mod oauth;
pub mod request;
pub mod run;
pub mod script;
pub mod sensitive;
pub mod series;
mod signatures;
pub mod store;
pub mod vars;
pub mod vault;
pub mod view;
pub mod yaml;
