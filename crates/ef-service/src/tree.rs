//! Everything stored under one document: the documents of its subcollections, and of theirs.
//! Names and update times only; no field is read. This is what "Delete with subcollections"
//! shows before it deletes anything.
//!
//! A document that has no fields of its own but has subcollections (Firestore calls it missing)
//! is not returned by a query, so what hangs below such a document is not found here.

use crate::{Service, gcp_error, is_document_path, wire_document};
use ef_api::{ErrorKind, Response, Tree, TreeDoc};
use ef_gcp::Client;
use ef_query::{Projection, Query, Source};
use ef_value::FieldPath;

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

/// Add the documents of `collection` to `out`, stopping once `out` is past the bound.
async fn documents(
    client: &mut Client,
    collection: &str,
    out: &mut Vec<TreeDoc>,
) -> Result<(), ef_gcp::Error> {
    let (parent, id) = collection.rsplit_once('/').unwrap_or(("", collection));
    let name = FieldPath::field(ef_query::NAME)
        .map_err(|_| ef_gcp::Error::Endpoint("the name field".to_owned()))?;
    let query = Query {
        source: Source {
            parent: Some(parent.to_owned()),
            collection_id: id.to_owned(),
            all_descendants: false,
        },
        projection: Projection::Fields(vec![name]),
        filter: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    };
    let mut after = None;
    // Each page adds at least one document or ends the loop, so the bound on `out` bounds it.
    while out.len() <= MAX_DOCS {
        let run = client.run_after(&query, PAGE, after.as_ref()).await?;
        let Some(last) = run.documents.last().cloned() else {
            break;
        };
        let full = i32::try_from(run.documents.len()).is_ok_and(|count| count >= PAGE);
        for document in run.documents {
            let wire = wire_document(client.target(), document);
            out.push(TreeDoc {
                path: wire.path,
                update_time: wire.update_time,
            });
        }
        if !full {
            break;
        }
        after = Some(last);
    }
    Ok(())
}

impl Service {
    /// The documents below the document at `path`, parents before children.
    pub(crate) async fn list_tree(&self, path: String) -> Response {
        if !is_document_path(&path) {
            return Response::error(ErrorKind::Invalid, "That is not a document path.");
        }
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        let mut docs: Vec<TreeDoc> = Vec::new();
        // `next` walks `docs` as they are found; the root is looked under first.
        let mut next = 0_usize;
        let mut under = path;
        loop {
            let ids = match collections(&mut client, &under).await {
                Ok(ids) => ids,
                Err(error) => return gcp_error(&error),
            };
            for id in ids {
                let collection = format!("{under}/{id}");
                if let Err(error) = documents(&mut client, &collection, &mut docs).await {
                    return gcp_error(&error);
                }
            }
            if docs.len() > MAX_DOCS {
                docs.truncate(MAX_DOCS);
                return Response::Tree(Tree {
                    docs,
                    partial: true,
                });
            }
            let Some(doc) = docs.get(next) else { break };
            under.clone_from(&doc.path);
            next += 1;
        }
        Response::Tree(Tree {
            docs,
            partial: false,
        })
    }
}
