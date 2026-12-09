use std::path::Path;

use anyhow::Result;
use jni::{
    JNIEnv,
    objects::{JObject, JString},
    sys::{jlong, jstring},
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

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_nexrelay_sender_SenderActivity_trustedCall(
    mut env: JNIEnv,
    _activity: JObject,
    operation: JString,
    identity: JString,
    peer: JString,
    payload: JString,
    source: JString,
) -> jstring {
    use nexrelay_transfer::trusted::{self, Identity};
    let result = (|| -> Result<String> {
        let mut read = |s: &JString| -> Result<String> { Ok(env.get_string(s)?.into()) };
        let operation = read(&operation)?;
        let payload = read(&payload)?;
        if operation == "identity" {
            return Ok(serde_json::to_string(&Identity::create(payload)?)?);
        }
        let identity = serde_json::from_str(&read(&identity)?)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        if operation == "pair" {
            let invitation = Invitation::parse(payload.as_bytes())?;
            let peer = runtime.block_on(trusted::pair(&invitation, &identity))?;
            return Ok(serde_json::to_string(&peer)?);
        }
        anyhow::ensure!(operation == "share", "unknown operation");
        let peer = serde_json::from_str(&read(&peer)?)?;
        let item = serde_json::from_str(&payload)?;
        let source = read(&source)?;
        let path = (!source.is_empty()).then(|| Path::new(&source));
        runtime.block_on(trusted::share(&identity, &peer, &item, path))?;
        Ok(String::new())
    })();
    match result.and_then(|value| Ok(env.new_string(value)?.into_raw())) {
        Ok(value) => value,
        Err(error) => {
            let _ = env.throw_new("java/io/IOException", format!("{error:#}"));
            std::ptr::null_mut()
        }
    }
}
