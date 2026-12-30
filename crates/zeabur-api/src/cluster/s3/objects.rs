//! A bucket's objects: list, read, write whole or in parts, copy, move and delete.
//!
//! S3 has no folders. A folder is a key prefix that ends in `/` [s3-folders]; a listing groups the
//! keys under it, a folder is made by writing the empty object `<prefix>/`, and deleting one
//! deletes every key under the prefix, a thousand at a time [s3-delete]. S3 cannot move either; a
//! move of one object copies it and deletes the old key [s3-copy].
//!
//! `SeaweedFS` keeps a directory for each folder, and lists it also when it is empty. Deleting the
//! key `<prefix>/` removes the directory if nothing is left in it. `SeaweedFS` itself removes a
//! directory whose last file was deleted or moved, but only after about two minutes
//! [seaweed-cleaner]. Zeabur does not do it sooner: the same request would delete a folder that
//! somebody made.
//!
//! A write that is not to replace an object carries `If-None-Match: *`, and the delete that ends a
//! move carries `If-Match` with the version that was there before the copy [s3-conditional], so
//! neither takes what another client writes meanwhile. `SeaweedFS` checks an upload's condition
//! from 3.97 on, and those of a copy and a delete from 4.18 on. An older one ignores them, so
//! Zeabur also looks for the object before it writes.
//!
//! The gateway holds the parts of an upload [s3-multipart], and the caller holds its ID and the
//! parts' tags. Nothing is kept here. The gateway keeps the parts of an upload that is neither
//! completed nor aborted. Zeabur aborts no upload on its own, because another client of the bucket
//! can own it.
//!
//! [s3-folders]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-folders.html
//! [s3-delete]: https://docs.aws.amazon.com/AmazonS3/latest/API/API_DeleteObjects.html
//! [seaweed-cleaner]: https://github.com/seaweedfs/seaweedfs/blob/4.57/weed/filer/empty_folder_cleanup/empty_folder_cleaner.go
//! [s3-copy]: https://docs.aws.amazon.com/AmazonS3/latest/API/API_CopyObject.html
//! [s3-conditional]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-requests.html
//! [s3-multipart]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/mpuoverview.html

use std::collections::BTreeSet;
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use futures_util::TryStreamExt as _;
use hyper::body::Incoming;
use md5::{Digest as _, Md5};
use rusty_s3::S3Action;
use rusty_s3::actions::{
    AbortMultipartUpload, CompleteMultipartUpload, CreateMultipartUpload, DeleteObject,
    DeleteObjects, DeleteObjectsResponse, GetObject, HeadObject, ListObjectsV2,
    ListObjectsV2Response, ObjectIdentifier, PutObject, UploadPart,
};

use super::{Answer, Failed, Gateway, Said, Signed, WriteResult};

/// The most keys a listing returns at once, and a delete takes.
pub(crate) const MAX_KEYS: usize = 1000;
/// The most parts of an upload [s3-multipart].
///
/// [s3-multipart]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/mpuoverview.html
pub(crate) const MAX_PARTS: u16 = 10_000;
/// How long the gateway may take for a copy, which reads and writes the whole object.
const COPY_TIME: Duration = Duration::from_mins(10);

/// Why an operation on a bucket stopped.
#[derive(Debug)]
pub(crate) enum Stopped {
    /// The request for `what` failed.
    Failed { what: String, why: Failed },
    /// An object has the key `key`, and the write was not to replace it.
    Exists { key: String },
    /// `from` changed after it was copied to `to`, so the move did not delete it.
    Changed { from: String, to: String },
    /// An upload's parts were not made an object, or the gateway did not say that they were. The
    /// same completion can be sent again.
    NotCompleted { key: String, why: Failed },
    /// The gateway took the request to copy `from`, then refused it.
    CopyRefused { from: String, why: Failed },
    /// The gateway did not say whether it copied `from`, so `to` can be the copy.
    CopyUnknown {
        from: String,
        to: String,
        why: Failed,
    },
}

impl Stopped {
    fn at(what: impl Into<String>) -> impl FnOnce(Failed) -> Self {
        let what = what.into();
        move |why| Self::Failed { what, why }
    }

    /// Why a write to `key` stopped: its condition did not hold, or its request for `what` failed.
    fn writing(key: &str, what: String) -> impl FnOnce(Failed) -> Self {
        move |why| {
            if unmet(&why) {
                Self::Exists {
                    key: key.to_owned(),
                }
            } else {
                Self::Failed { what, why }
            }
        }
    }
}

/// What `HeadObject` says of an object.
pub(crate) struct Head {
    pub(crate) size: u64,
    pub(crate) content_type: Option<String>,
    /// Its version, as `If-Match` takes it.
    etag: Option<String>,
}

/// An object's bytes, as they arrive.
pub(crate) struct Object {
    pub(crate) size: Option<u64>,
    pub(crate) content_type: Option<String>,
    pub(crate) bytes: Answer<Incoming>,
}

/// What is under a prefix.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    pub(crate) objects: u64,
    pub(crate) bytes: u64,
    /// There are more objects than were to be counted.
    pub(crate) more: bool,
}

/// The objects of one bucket at its gateway.
pub(crate) struct Objects(pub(crate) Gateway);

impl Objects {
    /// One level of the bucket: the keys and folders under `prefix`, after the token `after`.
    pub(crate) async fn list(
        &self,
        prefix: &str,
        after: Option<&str>,
    ) -> Result<ListObjectsV2Response, Stopped> {
        self.page(prefix, after, true).await
    }

    /// One page of the keys under `prefix`, after `token`: grouped by `/` with `folders`, else
    /// every key under it.
    async fn page(
        &self,
        prefix: &str,
        token: Option<&str>,
        folders: bool,
    ) -> Result<ListObjectsV2Response, Stopped> {
        let mut list = ListObjectsV2::new(&self.0.bucket, Some(&self.0.keys));
        list.with_prefix(prefix);
        list.with_max_keys(MAX_KEYS);
        if folders {
            list.with_delimiter("/");
        }
        if let Some(token) = token {
            list.with_continuation_token(token);
        }
        self.0
            .parse(
                Signed::new(list),
                Body::empty(),
                ListObjectsV2::parse_response,
            )
            .await
            .map_err(Stopped::at("the listing"))
    }

    /// Counts the objects under `prefix`, up to `most`.
    pub(crate) async fn count(&self, prefix: &str, most: u64) -> Result<Count, Stopped> {
        let mut count = Count::default();
        let mut token = None;
        loop {
            let page = self.page(prefix, token.as_deref(), false).await?;
            for object in page.contents {
                if count.objects == most {
                    count.more = true;
                    return Ok(count);
                }
                count.objects += 1;
                count.bytes += object.size.unwrap_or_default();
            }
            token = page.next_continuation_token;
            if token.is_none() {
                return Ok(count);
            }
        }
    }

    pub(crate) async fn head(&self, key: &str) -> Result<Head, Stopped> {
        let head = HeadObject::new(&self.0.bucket, Some(&self.0.keys), key);
        self.0
            .read(Signed::new(head), Body::empty())
            .await
            .and_then(|(headers, _)| {
                Ok(Head {
                    size: length_of(&headers).ok_or_else(|| {
                        Failed::Garbled("the answer has no Content-Length".to_owned())
                    })?,
                    content_type: content_type(&headers),
                    etag: etag(&headers),
                })
            })
            .map_err(Stopped::at(format!("object {key}")))
    }

    /// The object `key`, if there is one. Only a definite "not found" says that there is none: any
    /// other answer could hide an object that a write would replace.
    async fn find(&self, key: &str) -> Result<Option<Head>, Stopped> {
        match self.head(key).await {
            Ok(head) => Ok(Some(head)),
            Err(Stopped::Failed {
                why:
                    Failed::Refused {
                        status: StatusCode::NOT_FOUND,
                        ..
                    },
                ..
            }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Stops when the bucket has an object `key`, unless the write is to `replace` it.
    async fn free(&self, key: &str, replace: bool) -> Result<(), Stopped> {
        if !replace && self.find(key).await?.is_some() {
            return Err(Stopped::Exists {
                key: key.to_owned(),
            });
        }
        Ok(())
    }

    /// Reads an object as it arrives.
    pub(crate) async fn get(&self, key: &str) -> Result<Object, Stopped> {
        let get = GetObject::new(&self.0.bucket, Some(&self.0.keys), key);
        let (parts, bytes) = self
            .0
            .send(Signed::new(get), Body::empty())
            .await
            .map_err(Stopped::at(format!("object {key}")))?
            .into_parts();
        Ok(Object {
            size: length_of(&parts.headers),
            content_type: content_type(&parts.headers),
            bytes,
        })
    }

    /// Reads a whole object into memory; `None` once it is larger than `most` bytes.
    pub(crate) async fn get_small(
        &self,
        key: &str,
        most: usize,
    ) -> Result<Option<Vec<u8>>, Stopped> {
        let mut stream = self.get(key).await?.bytes;
        let mut bytes = Vec::new();
        while let Some(chunk) = stream
            .try_next()
            .await
            .map_err(Stopped::at(format!("object {key}")))?
        {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > most {
                return Ok(None);
            }
        }
        Ok(Some(bytes))
    }

    /// Writes `body` as it arrives. Its length must be known.
    pub(crate) async fn put(
        &self,
        key: &str,
        content_type: Option<String>,
        replace: bool,
        body: Body,
    ) -> Result<(), Stopped> {
        self.free(key, replace).await?;
        let mut put = PutObject::new(&self.0.bucket, Some(&self.0.keys), key);
        if let Some(kind) = content_type {
            put.headers_mut().insert("content-type", kind);
        }
        only_new(&mut put, replace);
        self.0
            .read(Signed::new(put), body)
            .await
            .map(drop)
            .map_err(Stopped::writing(key, format!("the upload of {key}")))
    }

    /// Starts an upload in parts and returns its ID.
    pub(crate) async fn start_upload(
        &self,
        key: &str,
        content_type: Option<String>,
        replace: bool,
    ) -> Result<String, Stopped> {
        self.free(key, replace).await?;
        let mut create = CreateMultipartUpload::new(&self.0.bucket, Some(&self.0.keys), key);
        if let Some(kind) = content_type {
            create.headers_mut().insert("content-type", kind);
        }
        self.0
            .parse(
                Signed::new(create),
                Body::empty(),
                CreateMultipartUpload::parse_response,
            )
            .await
            .map(|created| created.upload_id().to_owned())
            .map_err(Stopped::at(format!("the upload of {key}")))
    }

    /// Sends part `number` of the upload `id` as it arrives and returns its tag. The length of
    /// `body` must be known.
    pub(crate) async fn put_part(
        &self,
        key: &str,
        id: &str,
        number: u16,
        body: Body,
    ) -> Result<String, Stopped> {
        let part = UploadPart::new(&self.0.bucket, Some(&self.0.keys), key, number, id);
        self.0
            .read(Signed::new(part), body)
            .await
            .and_then(|(headers, _)| {
                etag(&headers)
                    .ok_or_else(|| Failed::Garbled("the answer to a part has no ETag".to_owned()))
            })
            .map_err(Stopped::at(format!("part {number} of the upload of {key}")))
    }

    /// Makes the object `key` of the upload `id`, whose parts have the tags `etags`, from part 1
    /// on.
    pub(crate) async fn complete_upload(
        &self,
        key: &str,
        id: &str,
        etags: &[String],
        replace: bool,
    ) -> Result<(), Stopped> {
        let tags = etags.iter().map(String::as_str);
        let mut complete =
            CompleteMultipartUpload::new(&self.0.bucket, Some(&self.0.keys), key, id, tags);
        only_new(&mut complete, replace);
        let signed = Signed::new(complete.clone());
        let body = Body::from(complete.body());
        let Err(why) = self
            .confirmed(signed, body, &WriteResult::Completed, "upload")
            .await
        else {
            return Ok(());
        };
        if unmet(&why) || no_upload(&why) {
            // An earlier completion, whose answer was lost, can have made the object.
            let stored = self.find(key).await?.and_then(|head| head.etag);
            if stored.is_some() && stored == joined_etag(etags) {
                return Ok(());
            }
        }
        let key = key.to_owned();
        Err(if unmet(&why) {
            Stopped::Exists { key }
        } else {
            Stopped::NotCompleted { key, why }
        })
    }

    /// Ends the upload `id` without an object. One that is over already is no error.
    pub(crate) async fn abort_upload(&self, key: &str, id: &str) -> Result<(), Stopped> {
        let abort = AbortMultipartUpload::new(&self.0.bucket, Some(&self.0.keys), key, id);
        match self.0.read(Signed::new(abort), Body::empty()).await {
            Err(why) if !no_upload(&why) => Err(Stopped::at(format!("the upload of {key}"))(why)),
            _ => Ok(()),
        }
    }

    /// Makes a folder: the empty object `prefix`, which ends in `/`.
    pub(crate) async fn make_folder(&self, prefix: &str) -> Result<(), Stopped> {
        let put = PutObject::new(&self.0.bucket, Some(&self.0.keys), prefix);
        self.0
            .read(Signed::new(put), Body::empty())
            .await
            .map(drop)
            .map_err(Stopped::at(format!("folder {prefix}")))
    }

    /// Copies one object inside the bucket.
    pub(crate) async fn copy(&self, from: &str, to: &str, replace: bool) -> Result<(), Stopped> {
        self.free(to, replace).await?;
        // `x-amz-copy-source` is `/<bucket>/<key>`, URL-encoded [s3-copy]: the path of the source's
        // path-style address.
        let source = self.0.bucket.object_url(from);
        let mut copy = PutObject::new(&self.0.bucket, Some(&self.0.keys), to);
        copy.headers_mut()
            .insert("x-amz-copy-source", source.path().to_owned());
        only_new(&mut copy, replace);
        let signed = Signed::new(copy).wait(COPY_TIME);
        let Err(why) = self
            .confirmed(signed, Body::empty(), &WriteResult::Copied, "copy")
            .await
        else {
            return Ok(());
        };
        let (from, to) = (from.to_owned(), to.to_owned());
        Err(match why {
            why if unmet(&why) => Stopped::Exists { key: to },
            Failed::Refused {
                status: StatusCode::OK,
                ..
            } => Stopped::CopyRefused { from, why },
            Failed::Refused { .. } => Stopped::at(format!("object {from}"))(why),
            Failed::Unreached(_) | Failed::BrokeOff(_) | Failed::TooLong | Failed::Garbled(_) => {
                Stopped::CopyUnknown { from, to, why }
            }
        })
    }

    /// Moves one object: copies it, then deletes the version that was copied.
    pub(crate) async fn rename(&self, from: &str, to: &str, replace: bool) -> Result<(), Stopped> {
        let what = format!("object {from}");
        let version = self.head(from).await?.etag.ok_or_else(|| {
            Stopped::at(&what)(Failed::Garbled("the answer has no ETag".to_owned()))
        })?;
        self.copy(from, to, replace).await?;
        let mut delete = DeleteObject::new(&self.0.bucket, Some(&self.0.keys), from);
        delete.headers_mut().insert("if-match", version);
        match self.0.read(Signed::new(delete), Body::empty()).await {
            Ok(_) => Ok(()),
            Err(why) if unmet(&why) => Err(Stopped::Changed {
                from: from.to_owned(),
                to: to.to_owned(),
            }),
            Err(why) => Err(Stopped::at(what)(why)),
        }
    }

    pub(crate) async fn delete(&self, key: &str) -> Result<(), Stopped> {
        let delete = DeleteObject::new(&self.0.bucket, Some(&self.0.keys), key);
        self.0
            .read(Signed::new(delete), Body::empty())
            .await
            .map(drop)
            .map_err(Stopped::at(format!("object {key}")))
    }

    /// Deletes the folder `prefix` and everything in it, and returns how many objects it had.
    pub(crate) async fn delete_folder(&self, prefix: &str) -> Result<u64, Stopped> {
        let mut objects = 0;
        let mut token = None;
        loop {
            let page = self.page(prefix, token.as_deref(), false).await?;
            let mut keys: Vec<String> = page.contents.into_iter().map(|o| o.key).collect();
            objects += keys.len() as u64;
            keys.extend(folders_of(prefix, &keys));
            for keys in keys.chunks(MAX_KEYS) {
                self.delete_keys(keys)
                    .await
                    .map_err(Stopped::at("the delete"))?;
            }
            token = page.next_continuation_token;
            if token.is_none() {
                return Ok(objects);
            }
        }
    }

    /// Deletes up to [`MAX_KEYS`] `keys` in one `DeleteObjects`, which needs the body's
    /// `Content-MD5`.
    async fn delete_keys(&self, keys: &[String]) -> Result<(), Failed> {
        let keys: Vec<_> = keys.iter().cloned().map(ObjectIdentifier::new).collect();
        let mut delete = DeleteObjects::new(&self.0.bucket, Some(&self.0.keys), keys.iter());
        delete.set_quiet(true);
        let signed = Signed::new(delete.clone());
        let (body, md5) = delete.body_with_md5();
        let deleted = self
            .0
            .parse(
                signed.header("content-md5", md5),
                Body::from(body),
                DeleteObjectsResponse::parse,
            )
            .await?;
        deleted.errors.into_iter().next().map_or(Ok(()), |e| {
            Err(Failed::Refused {
                status: StatusCode::OK,
                said: Said {
                    code: e.code,
                    message: format!("{}: {}", e.key, e.message),
                },
            })
        })
    }

    /// Sends a write whose answer must be `wanted`. S3 can answer a copy or a completion that
    /// fails with 200 and an `<Error>` [s3-complete].
    ///
    /// [s3-complete]: https://docs.aws.amazon.com/AmazonS3/latest/API/API_CompleteMultipartUpload.html
    async fn confirmed(
        &self,
        signed: Signed,
        body: Body,
        wanted: &WriteResult,
        name: &str,
    ) -> Result<(), Failed> {
        let (_, answer) = self.0.read(signed, body).await?;
        match WriteResult::read(&answer) {
            Some(result) if result == *wanted => Ok(()),
            Some(WriteResult::Error(said)) => Err(Failed::Refused {
                status: StatusCode::OK,
                said,
            }),
            Some(WriteResult::Copied | WriteResult::Completed) | None => {
                Err(Failed::Garbled(format!("missing or invalid {name} result")))
            }
        }
    }
}

/// The folder `prefix` and the folders in it that hold `keys`, each before the one it is in, as a
/// directory is only removed when it is empty.
fn folders_of(prefix: &str, keys: &[String]) -> Vec<String> {
    let mut folders = BTreeSet::from([prefix]);
    for key in keys {
        let ends = key.match_indices('/').map(|(slash, _)| slash + 1);
        folders.extend(
            ends.filter(|end| *end > prefix.len())
                .filter_map(|end| key.get(..end)),
        );
    }
    folders.into_iter().rev().map(str::to_owned).collect()
}

/// Lets `action` write only a key that has no object, unless it is to `replace` one.
fn only_new<'a>(action: &mut impl S3Action<'a>, replace: bool) {
    if !replace {
        action.headers_mut().insert("if-none-match", "*");
    }
}

/// Whether the gateway refused a request because its `If-Match` or `If-None-Match` did not hold.
fn unmet(error: &Failed) -> bool {
    matches!(error, Failed::Refused { status, said }
        if *status == StatusCode::PRECONDITION_FAILED || said.code == "PreconditionFailed")
}

/// Whether the gateway has no such upload: it was completed or aborted.
fn no_upload(error: &Failed) -> bool {
    matches!(error, Failed::Refused { said, .. } if said.code == "NoSuchUpload")
}

/// The `ETag` of the object that S3 makes of parts with these tags: the MD5 of their MD5s, and how
/// many they are [s3-integrity]. `None` when a tag is no MD5, as with some encryption.
///
/// [s3-integrity]: https://docs.aws.amazon.com/AmazonS3/latest/userguide/checking-object-integrity-upload.html
fn joined_etag(parts: &[String]) -> Option<String> {
    let mut all = Md5::new();
    for part in parts {
        let md5: [u8; 16] = hex::decode(part.trim_matches('"')).ok()?.try_into().ok()?;
        all.update(md5);
    }
    Some(format!(
        "\"{}-{}\"",
        hex::encode(all.finalize()),
        parts.len()
    ))
}

/// The `Content-Type` of a request or an answer, if it is a valid one.
pub(crate) fn content_type(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|t| !t.is_empty() && t.len() <= 255)
        .map(str::to_owned)
}

fn etag(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

fn length_of(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::body::Bytes;
    use axum::http::Request;
    use axum::response::{IntoResponse as _, Response};
    use http_body_util::BodyExt as _;
    use zeabur_kube::forward::PodPort;
    use zeabur_kube::memory::{MemoryCluster, State};

    use super::super::{Forward, Keys};
    use super::*;

    const ONE: &str = "\"f97c5d29941bfb1b2fdab0874906ab82\"";
    const TWO: &str = "\"b8a9f715dbb64fd5c56e7783c6820a61\"";
    /// The tag of the object made of the parts [`ONE`] and [`TWO`].
    const JOINED: &str = "\"1397b7ee3222e3980d0d20f23a871b02-2\"";

    /// The requests a gateway got, each as its method, address and conditions.
    type Got = Arc<Mutex<Vec<String>>>;

    /// The bucket `uploads`, reached through a port-forward, at a gateway that gives `answers` in
    /// turn.
    async fn bucket(answers: impl IntoIterator<Item = Response>) -> (Objects, Got) {
        let got = Got::default();
        let answers = Arc::new(Mutex::new(answers.into_iter().collect::<VecDeque<_>>()));
        let app = Router::new().fallback({
            let got = Arc::clone(&got);
            move |request: Request<Body>| {
                let (got, answers) = (Arc::clone(&got), Arc::clone(&answers));
                async move {
                    let (parts, body) = request.into_parts();
                    let mut line = vec![parts.method.to_string(), parts.uri.path().to_owned()];
                    line.extend(
                        form_urlencoded::parse(parts.uri.query().unwrap_or_default().as_bytes())
                            .filter(|(name, _)| !name.starts_with("X-Amz-"))
                            .map(|(name, value)| format!("{name}={value}")),
                    );
                    line.extend(["if-match", "if-none-match"].iter().filter_map(|name| {
                        let value = parts.headers.get(*name)?.to_str().unwrap();
                        Some(format!("{name}: {value}"))
                    }));
                    body.collect().await.unwrap();
                    got.lock().unwrap().push(line.join(" "));
                    answers.lock().unwrap().pop_front().unwrap()
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        let forward = Forward {
            cluster: Arc::new(MemoryCluster::new(State {
                forwards: [("lab/files-s3-0:8333".to_owned(), address)].into(),
                ..State::default()
            })),
            target: PodPort {
                namespace: "lab".to_owned(),
                pod: "files-s3-0".to_owned(),
                port: 8333,
            },
        };
        let keys = Keys {
            id: "id".to_owned(),
            secret: "secret".to_owned(),
        };
        let gateway = Gateway::new("files-s3.lab.svc", 8333, "uploads", keys, forward).unwrap();
        (Objects(gateway), got)
    }

    fn tagged(tag: &'static str) -> Response {
        ([("etag", tag)], "").into_response()
    }

    fn refused(status: StatusCode, code: &str) -> Response {
        let body = format!("<Error><Code>{code}</Code></Error>");
        (status, body).into_response()
    }

    fn not_found() -> Response {
        StatusCode::NOT_FOUND.into_response()
    }

    fn unmet_condition() -> Response {
        refused(StatusCode::PRECONDITION_FAILED, "PreconditionFailed")
    }

    /// An answer that ends before its first byte.
    fn lost() -> Response {
        let lost = async { Err::<Bytes, _>(std::io::Error::other("lost")) };
        Body::from_stream(futures_util::stream::once(lost)).into_response()
    }

    #[tokio::test]
    async fn a_write_that_is_not_to_replace_an_object_never_does() {
        // The object was there before, or another client wrote it meanwhile.
        for answers in [vec![tagged(ONE)], vec![not_found(), unmet_condition()]] {
            let writes = answers.len() - 1;
            let (bucket, got) = bucket(answers).await;
            let put = bucket.put("a.txt", None, false, Body::from("a")).await;
            assert!(matches!(put, Err(Stopped::Exists { key }) if key == "a.txt"));
            let expected = ["HEAD /uploads/a.txt", "PUT /uploads/a.txt if-none-match: *"];
            assert_eq!(*got.lock().unwrap(), expected[..=writes]);
        }
        let (bucket, got) = bucket([tagged(ONE)]).await;
        bucket
            .put("a.txt", None, true, Body::from("a"))
            .await
            .unwrap();
        assert_eq!(*got.lock().unwrap(), ["PUT /uploads/a.txt"]);
    }

    #[tokio::test]
    async fn an_unsure_answer_never_counts_as_a_free_name() {
        let (bucket, got) = bucket([StatusCode::SERVICE_UNAVAILABLE.into_response()]).await;
        let put = bucket.put("a.txt", None, false, Body::from("a")).await;
        assert!(matches!(put, Err(Stopped::Failed { what, .. }) if what == "object a.txt"));
        assert_eq!(*got.lock().unwrap(), ["HEAD /uploads/a.txt"]);
    }

    #[tokio::test]
    async fn an_upload_in_parts_starts_sends_and_completes() {
        let (bucket, got) = bucket([
            not_found(),
            "<InitiateMultipartUploadResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\
             <UploadId>u1</UploadId></InitiateMultipartUploadResult>"
                .into_response(),
            tagged(ONE),
            tagged(TWO),
            "<CompleteMultipartUploadResult><ETag>x</ETag></CompleteMultipartUploadResult>"
                .into_response(),
        ])
        .await;
        let id = bucket.start_upload("a.txt", None, false).await.unwrap();
        let mut tags = Vec::new();
        for (number, bytes) in [(1, "one"), (2, "two")] {
            let tag = bucket
                .put_part("a.txt", &id, number, Body::from(bytes))
                .await;
            tags.push(tag.unwrap());
        }
        assert_eq!(tags, [ONE, TWO]);
        bucket
            .complete_upload("a.txt", &id, &tags, false)
            .await
            .unwrap();
        assert_eq!(
            *got.lock().unwrap(),
            [
                "HEAD /uploads/a.txt",
                "POST /uploads/a.txt uploads=1",
                "PUT /uploads/a.txt partNumber=1 uploadId=u1",
                "PUT /uploads/a.txt partNumber=2 uploadId=u1",
                "POST /uploads/a.txt uploadId=u1 if-none-match: *",
            ]
        );
    }

    #[tokio::test]
    async fn a_lost_completion_is_unclear_and_the_next_one_tells() {
        let tags = [ONE, TWO].map(str::to_owned);
        let gone = || refused(StatusCode::NOT_FOUND, "NoSuchUpload");
        let (bucket, _) = bucket([
            lost(),
            gone(),
            tagged(JOINED),
            unmet_condition(),
            tagged(JOINED),
            gone(),
            tagged("\"other\""),
            unmet_condition(),
            tagged("\"other\""),
        ])
        .await;
        let complete = async || bucket.complete_upload("a.txt", "u1", &tags, false).await;
        assert!(matches!(
            complete().await,
            Err(Stopped::NotCompleted {
                why: Failed::Unreached(_) | Failed::BrokeOff(_),
                ..
            })
        ));
        // The object is the one of these parts.
        complete().await.unwrap();
        complete().await.unwrap();
        // The object is another one.
        assert!(matches!(
            complete().await,
            Err(Stopped::NotCompleted {
                why: Failed::Refused { .. },
                ..
            })
        ));
        assert!(matches!(complete().await, Err(Stopped::Exists { .. })));
    }

    #[tokio::test]
    async fn an_upload_that_is_over_can_be_aborted_again() {
        let (bucket, got) = bucket([
            StatusCode::NO_CONTENT.into_response(),
            refused(StatusCode::NOT_FOUND, "NoSuchUpload"),
            refused(StatusCode::INTERNAL_SERVER_ERROR, "InternalError"),
        ])
        .await;
        bucket.abort_upload("a.txt", "u1").await.unwrap();
        bucket.abort_upload("a.txt", "u1").await.unwrap();
        assert!(bucket.abort_upload("a.txt", "u1").await.is_err());
        assert_eq!(got.lock().unwrap()[0], "DELETE /uploads/a.txt uploadId=u1");
    }

    #[tokio::test]
    async fn a_move_deletes_the_source_only_after_a_sure_copy() {
        let copied = || "<CopyObjectResult><ETag>x</ETag></CopyObjectResult>".into_response();
        let deletes = "DELETE /uploads/a.txt if-match: ";
        let moved = async |answers: Vec<Response>| {
            let (bucket, got) = bucket([tagged(ONE), not_found()].into_iter().chain(answers)).await;
            let result = bucket.rename("a.txt", "b.txt", false).await;
            let last = got.lock().unwrap().last().unwrap().clone();
            (result, last)
        };
        for unsure in [lost(), "".into_response()] {
            let (result, last) = moved(vec![unsure]).await;
            assert!(matches!(result, Err(Stopped::CopyUnknown { .. })));
            assert_eq!(last, "PUT /uploads/b.txt if-none-match: *");
        }
        let (result, last) = moved(vec![refused(StatusCode::OK, "InternalError")]).await;
        assert!(matches!(result, Err(Stopped::CopyRefused { .. })));
        assert_eq!(last, "PUT /uploads/b.txt if-none-match: *");
        let (result, last) = moved(vec![copied(), unmet_condition()]).await;
        assert!(matches!(result, Err(Stopped::Changed { .. })));
        assert_eq!(last, format!("{deletes}{ONE}"));
        let (result, last) = moved(vec![copied(), StatusCode::NO_CONTENT.into_response()]).await;
        assert!(result.is_ok());
        assert_eq!(last, format!("{deletes}{ONE}"));
    }

    #[tokio::test]
    async fn a_small_read_stops_at_its_limit() {
        // An object without an end.
        let endless = futures_util::stream::repeat_with(|| {
            Ok::<_, std::io::Error>(Bytes::from_static(&[b'a'; 1024]))
        });
        let (bucket, _) = bucket([
            Body::from_stream(endless).into_response(),
            "four".into_response(),
        ])
        .await;
        assert_eq!(bucket.get_small("a.log", 10_000).await.unwrap(), None);
        let whole = bucket.get_small("a.txt", 4).await.unwrap();
        assert_eq!(whole.as_deref(), Some(&b"four"[..]));
    }

    #[test]
    fn parts_give_the_tag_of_their_object() {
        // The MD5s of `one` and `two`, and the MD5 of the two together.
        let parts = [ONE, TWO.trim_matches('"')].map(str::to_owned);
        assert_eq!(joined_etag(&parts).as_deref(), Some(JOINED));
        assert_eq!(joined_etag(&["\"x\"".to_owned()]), None);
    }
}
