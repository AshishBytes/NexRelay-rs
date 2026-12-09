use std::path::Path;

use anyhow::Result;
use jni::{
    JNIEnv,
    objects::{JObject, JString},
    sys::jlong,
};
use nexrelay_protocol::Invitation;

// Kotlin invokes this synchronously from its file-transfer worker.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_nexrelay_sender_SenderActivity_sendFile(
    mut env: JNIEnv,
    _activity: JObject,
    ticket: JString,
    source: JString,
) -> jlong {
    let result = (|| -> Result<u64> {
        let ticket: String = env.get_string(&ticket)?.into();
        let source: String = env.get_string(&source)?.into();
        let invitation = Invitation::parse(ticket.as_bytes())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(nexrelay_transfer::send(&invitation, Path::new(&source)))
    })();
    match result {
        Ok(size) => size as jlong,
        Err(error) => {
            let _ = env.throw_new("java/io/IOException", error.to_string());
            -1
        }
    }
}
