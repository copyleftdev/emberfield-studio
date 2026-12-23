//! Everything stored under one document: the documents of its subcollections, and of theirs.
//! Each comes with its update time and its fields: the listing costs one read a document with
//! or without them, and the fields are what the activity log says a delete removed. This is
//! what "Delete with subcollections" shows before it deletes anything.
//!
//! The walk lists each collection with missing documents shown (Firestore's name for a document
//! that was never written, or was deleted, and still has documents below it). A missing
//! document has nothing to delete, but what hangs below it is found and listed.

use crate::{Service, gcp_error, is_collection_path, is_document_path};
use ef_api::{ErrorKind, Missing, Response, Tree, TreeDoc};
use ef_gcp::Client;

/// The most documents listed under one document. A bound: a larger tree is reported as partial
/// and is not offered for deletion.
const MAX_DOCS: usize = 2000;
/// The page size of each listing query. A bound on one answer.
const PAGE: i32 = 300;
/// The most pages of collection IDs followed under one document. A bound on the loop.
const MAX_ID_PAGES: usize = 16;

/// The subcollection IDs of the document at `path`.
async fn collections(client: &mut Client, path: &str) -> Result<Vec<String>, ef_gcp::Error> {
    let mut ids = Vec::new();
    let mut token = None;
    for _page in 0..MAX_ID_PAGES {
        let page = client.list_collection_ids(Some(path), token).await?;
        ids.extend(page.ids);
        token = page.next_page_token;
        if token.is_none() {
            break;
        }
    }
    Ok(ids)
}

/// How many documents are looked under at once. A bound on the requests in flight.
const WIDTH: usize = 8;
/// The most names read when looking for missing documents in one collection. A bound: each
/// name read is billed as a document read.
const MAX_MISSING_SCAN: usize = 2000;

/// One document the walk met. A missing one has no update time: it is looked under, not listed.
struct Found {
    path: String,
    update_time: Option<String>,
    fields: ef_value::Fields,
}

/// Add the documents of `collection` to `out`, missing ones included, stopping once `out` is
/// past `most`. With `whole` each comes with its fields.
async fn documents(
    client: &mut Client,
    collection: &str,
    most: usize,
    whole: bool,
    out: &mut Vec<Found>,
) -> Result<(), ef_gcp::Error> {
    let mut token = None;
    // Each page adds at least one document or ends the loop, so the bound on `out` bounds it.
    while out.len() <= most {
        let page = if whole {
            client.list_whole(collection, PAGE, token).await?
        } else {
            client.list_names(collection, PAGE, token).await?
        };
        if page.documents.is_empty() {
            break;
        }
        for listed in page.documents {
            let path = client
                .target()
                .relative(&listed.name)
                .unwrap_or(&listed.name);
            out.push(Found {
                path: path.to_owned(),
                update_time: listed.update_time.map(|t| t.to_string()),
                fields: listed.fields,
            });
        }
        token = page.next_page_token;
        if token.is_none() {
            break;
        }
    }
    Ok(())
}

/// Every document directly below the document at `under`, in all its subcollections.
async fn below(mut client: Client, under: String) -> Result<Vec<Found>, ef_gcp::Error> {
    let mut out = Vec::new();
    for id in collections(&mut client, &under).await? {
        documents(
            &mut client,
            &format!("{under}/{id}"),
            MAX_DOCS,
            true,
            &mut out,
        )
        .await?;
    }
    Ok(out)
}

/// The listing as it is answered: missing documents were only looked under.
fn tree_of(found: Vec<Found>, partial: bool) -> Response {
    let mut docs: Vec<TreeDoc> = found
        .into_iter()
        .filter(|doc| doc.update_time.is_some())
        .map(|doc| TreeDoc {
            path: doc.path,
            update_time: doc.update_time,
            fields: ef_value::encode_fields(&doc.fields),
        })
        .collect();
    docs.truncate(MAX_DOCS);
    Response::Tree(Tree { docs, partial })
}

impl Service {
    /// The documents below the document at `path`, parents before children. Up to [`WIDTH`]
    /// documents are looked under at a time.
    pub(crate) async fn list_tree(&self, path: String) -> Response {
        if !is_document_path(&path) {
            return Response::error(ErrorKind::Invalid, "That is not a document path.");
        }
        let client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        let mut found: Vec<Found> = Vec::new();
        // `next` walks `found` as it grows; the root is looked under first.
        let mut next = 0_usize;
        let mut wave = vec![path];
        // Each turn looks under at least one document not looked under before, and `found` is
        // bounded, so the loop ends.
        while !wave.is_empty() {
            let tasks: Vec<_> = wave
                .drain(..)
                .map(|under| tokio::spawn(below(client.clone(), under)))
                .collect();
            for task in tasks {
                match task.await {
                    Ok(Ok(docs)) => found.extend(docs),
                    Ok(Err(error)) => return gcp_error(&error),
                    Err(_) => {
                        return Response::error(ErrorKind::Other, "The listing stopped early.");
                    }
                }
            }
            if found.len() > MAX_DOCS {
                return tree_of(found, true);
            }
            wave = found
                .iter()
                .skip(next)
                .take(WIDTH)
                .map(|doc| doc.path.clone())
                .collect();
            next += wave.len();
        }
        tree_of(found, false)
    }

    /// The missing documents of the collection at `collection`: never written, or deleted, with
    /// documents still below them. A query does not return them, so the grid cannot show them.
    pub(crate) async fn list_missing(&self, collection: String) -> Response {
        if !is_collection_path(&collection) {
            return Response::error(ErrorKind::Invalid, "That is not a collection path.");
        }
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        let mut found = Vec::new();
        if let Err(error) = documents(
            &mut client,
            &collection,
            MAX_MISSING_SCAN,
            false,
            &mut found,
        )
        .await
        {
            return gcp_error(&error);
        }
        let read = found.len();
        Response::Missing(Missing {
            paths: found
                .into_iter()
                .filter(|doc| doc.update_time.is_none())
                .map(|doc| doc.path)
                .collect(),
            read,
            partial: read > MAX_MISSING_SCAN,
        })
    }
}
