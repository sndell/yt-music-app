//! A YouTube Music client of our own: the InnerTube endpoints the web app
//! uses, the browser-cookie sign-in it accepts, and parsers that turn its
//! renderer trees into the page's payloads.

pub mod auth;
pub mod client;
pub mod nav;
pub mod parse;

pub use client::Client;
