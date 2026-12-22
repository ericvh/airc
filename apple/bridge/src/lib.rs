//! The C interface of `include/airc.h`.
//!
//! Strings are UTF-8 and end with a zero byte. A reply is the JSON of an
//! `airc_api::api::Response`: `{"ok":true,"result":…}` or
//! `{"ok":false,"error":{"code":…,"message":…,"retryable":…}}`. It is valid
//! during the call of its [`Reply`] only.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;
use std::sync::Arc;

use airc_api::api::{Error, Response};
use secrecy::SecretString;

pub mod node;

use node::{Node, runtime};

/// Receives one reply, once, on a thread of the runtime.
pub type Reply = extern "C" fn(context: *mut c_void, reply: *const c_char);

/// Receives the started node, or null and the reply that says why not.
pub type Started = extern "C" fn(context: *mut c_void, node: *const Node, reply: *const c_char);

/// The caller's pointer, handed back with the reply.
struct Context(*mut c_void);

// SAFETY: the bridge never dereferences the pointer. The header requires
// that it may be used on another thread.
unsafe impl Send for Context {}

impl Context {
    fn reply(self, reply: Reply, response: &Response) {
        reply(self.0, encoded(response).as_ptr());
    }

    fn started(self, started: Started, node: Result<Node, Error>) {
        let (node, response) = match node {
            Ok(node) => (
                Arc::into_raw(Arc::new(node)),
                Ok(serde_json::json!({})).into(),
            ),
            Err(error) => (std::ptr::null(), Err(error).into()),
        };
        started(self.0, node, encoded(&response).as_ptr());
    }
}

/// JSON escapes control characters, so the text holds no zero byte.
fn encoded(response: &Response) -> CString {
    CString::new(serde_json::to_vec(response).expect("a response serializes"))
        .expect("JSON holds no zero byte")
}

/// # Safety
///
/// `text` is null or a string that ends with a zero byte.
unsafe fn text(text: *const c_char) -> Result<String, Error> {
    if text.is_null() {
        return Err(Error::argument("null string"));
    }
    // SAFETY: not null, and the caller gives a terminated string.
    let text = unsafe { CStr::from_ptr(text) };
    text.to_str()
        .map(str::to_owned)
        .map_err(|_| Error::argument("text encoding"))
}

/// Whether the directory holds an identity.
///
/// # Safety
///
/// `dir` is null or a string that ends with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airc_has_identity(dir: *const c_char) -> bool {
    // SAFETY: required of the caller.
    unsafe { text(dir) }.is_ok_and(|dir| node::has_identity(&PathBuf::from(dir)))
}

/// Creates an identity whose secret keys are sealed under `passphrase`.
///
/// # Safety
///
/// Each string is null or ends with a zero byte. `context` may be used on
/// another thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airc_create_identity(
    dir: *const c_char,
    suite: *const c_char,
    passphrase: *const c_char,
    context: *mut c_void,
    reply: Reply,
) {
    let context = Context(context);
    // SAFETY: required of the caller.
    let arguments = unsafe { (text(dir), text(suite), text(passphrase)) };
    runtime().spawn_blocking(move || {
        let created = (|| {
            let (dir, suite, passphrase) = arguments;
            let (dir, passphrase) = (PathBuf::from(dir?), SecretString::from(passphrase?));
            node::create_identity(&dir, &suite?, &passphrase)?;
            Ok(serde_json::json!({}))
        })();
        context.reply(reply, &created.into());
    });
}

/// Starts the daemon of a directory. The node given to `started` is
/// released with [`airc_node_free`].
///
/// # Safety
///
/// Each string is null or ends with a zero byte. `context` may be used on
/// another thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airc_node_start(
    dir: *const c_char,
    passphrase: *const c_char,
    loopback: bool,
    context: *mut c_void,
    started: Started,
) {
    let context = Context(context);
    // SAFETY: required of the caller.
    let arguments = unsafe { (text(dir), text(passphrase)) };
    runtime().spawn(async move {
        let node = async {
            let (dir, passphrase) = (PathBuf::from(arguments.0?), arguments.1?);
            Node::start(&dir, SecretString::from(passphrase), loopback).await
        };
        context.started(started, node.await);
    });
}

/// # Safety
///
/// `node` came from [`airc_node_start`] and was not freed.
unsafe fn retained(node: *const Node) -> Arc<Node> {
    // SAFETY: the pointer came from `Arc::into_raw`, and its count is at
    // least one until `airc_node_free`.
    unsafe {
        Arc::increment_strong_count(node);
        Arc::from_raw(node)
    }
}

/// Sends one request of the local API.
///
/// # Safety
///
/// `node` came from [`airc_node_start`] and was not freed. `request` is null
/// or ends with a zero byte. `context` may be used on another thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airc_node_call(
    node: *const Node,
    request: *const c_char,
    context: *mut c_void,
    reply: Reply,
) {
    let context = Context(context);
    // SAFETY: required of the caller.
    let (node, request) = unsafe { (retained(node), text(request)) };
    runtime().spawn(async move {
        let response = match request {
            Ok(request) => node.call(&request).await,
            Err(error) => Err(error).into(),
        };
        context.reply(reply, &response);
    });
}

/// Stops the daemon and replies once its directory can be used again.
///
/// # Safety
///
/// `node` came from [`airc_node_start`] and was not freed. `context` may be
/// used on another thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airc_node_stop(node: *const Node, context: *mut c_void, reply: Reply) {
    let context = Context(context);
    // SAFETY: required of the caller.
    let node = unsafe { retained(node) };
    runtime().spawn(async move {
        node.stop().await;
        context.reply(reply, &Ok(serde_json::json!({})).into());
    });
}

/// Releases a node. Calls in progress keep it until they reply.
///
/// # Safety
///
/// `node` came from [`airc_node_start`] and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn airc_node_free(node: *const Node) {
    if !node.is_null() {
        // SAFETY: gives back the count `airc_node_start` handed out.
        drop(unsafe { Arc::from_raw(node) });
    }
}
