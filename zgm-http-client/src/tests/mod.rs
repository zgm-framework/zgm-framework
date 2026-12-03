//! Tests of the client against servers of HTTPS on 127.0.0.1, with a test authority the client
//! trusts through a function only these tests see. They lie in the crate, not in `tests/`, for
//! that function.

mod answer_size;
mod get;
mod inside;
mod post_form;
mod retry;
mod server;
