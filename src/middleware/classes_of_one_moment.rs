//! Withholds an ontology read during which a sync added classes.
//!
//! What is hidden from a caller is worked out first
//! ([`HiddenClasses::with_unknown`](crate::services::ontology_visibility::HiddenClasses::with_unknown)),
//! and the classes are read after that. If a sync adds some in between, there can be classes in what
//! was read that the first answer does not know of, private ones too. The store tells of it
//! ([`OntologyRepository::last_corpus_addition`]), and the caller has to ask again. A class that a
//! sync takes away does no harm: the reader misses it or sees what they could see before.
//!
//! Only reads work out what is hidden, so nothing that was written is reported as failed.

use std::cell::RefCell;
use std::future::Future;

use actix_web::body::{BoxBody, MessageBody};
use actix_web::dev::{ServiceRequest, ServiceResponse};
use actix_web::middleware::Next;
use actix_web::{web, Error};
use visionclaw_domain::ports::ontology_repository::OntologyRepository;

use crate::app_state::AppState;
use crate::handlers::graph_access::pages_not_loaded;

tokio::task_local! {
    /// The last addition when the read going on worked out what is hidden, once it did.
    static JUDGED_AFTER: RefCell<Option<Option<String>>>;
}

async fn last_addition(ontology: &dyn OntologyRepository) -> Result<Option<String>, String> {
    let last = ontology.last_corpus_addition().await;
    last.map_err(|e| format!("reading the last addition of classes: {e}"))
}

/// The read going on works out now what is hidden. The first time counts. Outside of
/// [`unless_overtaken`] this does nothing.
pub async fn judged_now(ontology: &dyn OntologyRepository) -> Result<(), String> {
    if JUDGED_AFTER.try_with(|judged| judged.borrow().is_none()) == Ok(true) {
        let last = last_addition(ontology).await?;
        JUDGED_AFTER.with(|judged| judged.replace(Some(last)));
    }
    Ok(())
}

/// What `read` gives, and why it must not go out if it must not: a sync added classes to `ontology` after `read` had
/// worked out what is hidden.
pub async fn unless_overtaken<T>(
    ontology: &dyn OntologyRepository,
    read: impl Future<Output = T>,
) -> (T, Result<(), String>) {
    let judged = async { (read.await, JUDGED_AFTER.with(|judged| judged.take())) };
    let (answer, judged) = JUDGED_AFTER.scope(RefCell::default(), judged).await;
    let good = match judged {
        Some(before) => match last_addition(ontology).await {
            Ok(now) if now == before => Ok(()),
            Ok(_) => Err("a sync added classes meanwhile".into()),
            Err(e) => Err(e),
        },
        None => Ok(()),
    };
    (answer, good)
}

/// The layer, for `actix_web::middleware::from_fn`.
pub async fn classes_of_one_moment(
    req: ServiceRequest,
    next: Next<impl MessageBody + 'static>,
) -> Result<ServiceResponse<BoxBody>, Error> {
    let Some(state) = req.app_data::<web::Data<AppState>>().cloned() else {
        return Ok(next.call(req).await?.map_into_boxed_body());
    };
    let ontology = state.ontology_repository.as_ref();
    let (answer, good) = unless_overtaken(ontology, next.call(req)).await;
    let answer = answer?.map_into_boxed_body();
    Ok(match good {
        Ok(()) => answer,
        Err(why) => answer.into_response(pages_not_loaded(why).error_response()),
    })
}
