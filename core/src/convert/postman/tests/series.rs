//! `pm.info`, `pm.iterationData` et `setNextRequest`, traduits puis joués à une place dans une série.

use super::scripts::{PRE, job, played_as, translated, written};
use crate::script::Runner;
use crate::series::Next;
use serde_json::json;

const READ: &str = "pm.environment.set('lu', [pm.info.iteration, pm.info.iterationCount, iteration, data.n,
    pm.iterationData.get('n'), pm.iterationData.has('x'), pm.iterationData.toObject(), pm.variables.get('n')]);";

#[tokio::test]
async fn a_translated_script_knows_its_place() {
    let (code, reasons) = translated(PRE, READ);
    assert!(reasons.is_empty(), "{reasons:?}\n{code}");
    let mut alone = job(&code, false);
    let mut runner = Runner::new().unwrap();
    let outcome = played_as(&mut runner, &alone).await;
    let expected = json!([0, 1, 0, null, null, false, {}, null]);
    assert_eq!(written(&outcome, "lu"), Some(expected));
    alone.request.iteration = Some((2, 5));
    alone.request.iteration_data = Some(r#"{"n":7}"#.to_owned());
    let outcome = played_as(&mut runner, &alone).await;
    let expected = json!([2, 5, 2, 7, 7, false, {"n": 7}, 7]);
    assert_eq!(written(&outcome, "lu"), Some(expected));
}

#[tokio::test]
async fn a_translated_script_chooses_what_comes_next() {
    let mut runner = Runner::new().unwrap();
    for (code, next) in [
        ("postman.setNextRequest(null)", Next::End),
        ("pm.execution.setNextRequest(null)", Next::End),
        (
            "pm.execution.setNextRequest('Suite')",
            Next::Request("Suite".into()),
        ),
        (
            "postman.setNextRequest('Suite')",
            Next::Request("Suite".into()),
        ),
    ] {
        let (code, reasons) = translated(PRE, code);
        assert!(reasons.is_empty(), "{reasons:?}\n{code}");
        let outcome = played_as(&mut runner, &job(&code, false)).await;
        assert_eq!(outcome.request.next_request, Some(next), "{code}");
        assert!(!outcome.request.stop_execution, "{code}");
    }
}
