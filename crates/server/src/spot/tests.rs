use super::*;
use crate::config::with_vars;
use serde_json::json;
fn cutoff() -> Timestamp {
    "2026-11-28T05:00:00Z".parse().unwrap()
}

#[tokio::test]
async fn the_only_outbound_fields_are_dates_or_duration_and_the_header_is_sensitive() {
    let spot = with_vars(
        &|name| (name == "SPOT_PRICE_API_KEY").then(|| "synthetic-only".into()),
        Spot::from_vars,
    )
    .unwrap();
    assert!(!format!("{spot:?}").contains("synthetic-only"));
    let Source::Online(client) = spot.source else {
        panic!("no client")
    };
    let date = "2026-03-29".parse().unwrap();
    for (query, path) in [
        (
            Query::History(date, date),
            "history?from=2026-03-29&to=2026-03-29",
        ),
        (
            Query::Cheapest(142, cutoff()),
            "cheapest?duration=142&endTime=2026-11-28T05:00:00Z",
        ),
        (Query::All, "all"),
    ] {
        let request = client.request(query).unwrap();
        assert_eq!(
            request.url().as_str(),
            format!("https://spot.calmdonut.com/api/v1/price/{path}")
        );
        assert_eq!(request.method(), reqwest::Method::GET);
        assert!(request.body().is_none());
        assert_eq!(request.headers().len(), 1);
        assert!(request.headers()["authorization"].is_sensitive());
        assert_eq!(request.headers()["authorization"], "Bearer synthetic-only");
    }
}

#[test]
fn startup_validates_the_optional_inputs_without_echoing_them() {
    for name in [
        "SPOT_PRICE_API_KEY",
        "HOME_CHARGING_KW",
        "HOME_LOSS_PERCENT",
        "HOME_USABLE_KWH",
    ] {
        let error = with_vars(
            &|key| (key == name).then(|| "not valid".into()),
            Spot::from_vars,
        )
        .unwrap_err();
        assert_eq!(error.name(), name);
        assert!(!format!("{error:?}").contains("not valid"));
    }
    let spot = with_vars(
        &|key| (key == "HOME_CHARGING_KW").then(|| "7.4".into()),
        Spot::from_vars,
    )
    .unwrap();
    assert!(matches!(spot.source, Source::Disabled));
    assert_eq!(spot.model.power_kw, 7.4);
}

#[test]
fn only_actual_total_prices_are_consumed_and_invalid_intervals_do_not_double_bill() {
    let entry = r#"{"deliveryStart":"2026-10-25T01:00:00Z","deliveryEnd":"2026-10-25T01:15:00Z","spotCentsKwh":-15,"totalCentsKwh":3,"totalCentsKwh":7}"#;
    let item: Value = serde_json::from_str(entry).unwrap();
    let list = prices(&json!({"prices":[item]})).unwrap();
    assert_eq!(list[0].cents_kwh, 7.0);
    for value in [
        json!({"prices":[item,item]}),
        json!({"forecast":true, "prices":[item]}),
        json!({"prices":[["2026-10-25T01:00:00Z","2026-10-25T01:15:00Z",0]]}),
        json!({"prices":[{"estimatedTotalCentsKwh": 2}]}),
        json!([true, [item]]),
    ] {
        assert!(prices(&value).is_none());
    }
}

#[tokio::test]
async fn fixture_uses_the_returned_local_window_and_does_not_turn_a_404_into_a_bargain() {
    let spot = Spot::fixture();
    let v = spot
        .get(Query::Cheapest(56, cutoff()), Some("charge-plan"))
        .await
        .unwrap();
    let w = window(&v).unwrap();
    assert_eq!(w.from, "2026-11-27T22:00:00Z".parse::<Timestamp>().unwrap());
    assert_eq!(w.to, "2026-11-27T23:00:00Z".parse::<Timestamp>().unwrap());
    assert_eq!(
        spot.get(Query::Cheapest(1, cutoff()), Some("charge-limit"))
            .await,
        Err(Failure::Insufficient)
    );
    assert_eq!(
        Spot::disabled().get(Query::All, None).await,
        Err(Failure::Disabled)
    );
    assert!(spot.list(Query::All, None).await.unwrap().is_empty());
}

#[tokio::test]
async fn the_adapter_rejects_redirects_and_oversized_replies_without_exposing_the_body() {
    let reply = |status, size| {
        axum::http::Response::builder()
            .status(status)
            .body(vec![b'x'; size])
            .unwrap()
            .into()
    };
    for (status, size) in [(302, 10), (401, 10), (200, 2 * 1024 * 1024 + 1)] {
        assert_eq!(
            http::read(reply(status, size), Query::All)
                .await
                .unwrap_err(),
            Failure::Unavailable
        );
    }
    assert_eq!(
        http::read(reply(404, 10), Query::Cheapest(15, cutoff()))
            .await
            .unwrap_err(),
        Failure::Insufficient
    );
    assert_eq!(
        http::read(reply(404, 10), Query::All).await.unwrap_err(),
        Failure::Unavailable
    );
}
