use domain::{Action, Effect, Host, Id, Labels};
use rusqlite::Connection;
use store::audit::{self, Integrity};
use store::{Approval, ApprovalError, Choice, Store, StoreError};
use tempfile::{TempDir, tempdir};

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 60 * 60 * 1000;
const PRIVATE: Labels = Labels {
    private: true,
    untrusted: false,
};

struct Test {
    store: Store,
    project_id: Id,
    dir: TempDir,
}

impl Test {
    async fn new() -> Self {
        let dir = tempdir().unwrap();
        let store = Store::open(&dir.path().join("app.db")).unwrap();
        let project_id = store
            .read(|connection| {
                let sql = "SELECT id FROM projects";
                Ok(connection.query_row(sql, [], |row| row.get::<_, String>(0))?)
            })
            .await
            .unwrap()
            .parse()
            .unwrap();
        Self {
            store,
            project_id,
            dir,
        }
    }

    fn action(&self, effect: Effect) -> Action {
        Action {
            project_id: self.project_id,
            instance_id: Id::new(),
            tool: "web".into(),
            arguments: r#"{"text":"INVENTED"}"#.into(),
            effect,
        }
    }

    async fn request(&self, effect: Effect) -> Approval {
        let action = self.action(effect);
        self.store
            .request_approval(action, PRIVATE, NOW)
            .await
            .unwrap()
    }

    async fn allowed(&self) -> Approval {
        let approval = self.request(Effect::ChangeOutside).await;
        self.decide(&approval, Choice::AllowOnce, NOW)
            .await
            .unwrap();
        approval
    }

    async fn decide(
        &self,
        approval: &Approval,
        choice: Choice,
        now: i64,
    ) -> Result<(), ApprovalError> {
        self.store
            .decide_approval(approval.id, approval.hash, choice, now)
            .await
    }

    async fn consume(&self, approval: &Approval, now: i64) -> Result<(), ApprovalError> {
        self.store
            .consume_approval(approval.id, &approval.action, now)
            .await
    }

    async fn pending(&self, now: i64) -> Vec<Id> {
        let pending = self.store.pending_approvals(now).await.unwrap();
        pending.iter().map(|approval| approval.id).collect()
    }

    /// The audit log as "actor action", from the oldest.
    async fn audit(&self) -> Vec<String> {
        self.store
            .read(|connection| {
                let sql = "SELECT actor || ' ' || action FROM audit_log ORDER BY seq";
                let mut statement = connection.prepare(sql)?;
                let rows = statement.query_map([], |row| row.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }

    async fn saved_arguments(&self) -> i64 {
        self.store
            .read(|connection| {
                let sql = "SELECT count(arguments) FROM approvals";
                Ok(connection.query_row(sql, [], |row| row.get(0))?)
            })
            .await
            .unwrap()
    }
}

fn send_to(host: &str) -> Effect {
    Effect::SendOut {
        host: Host::parse(host).unwrap(),
    }
}

#[tokio::test]
async fn a_request_is_shown_whole() {
    let test = Test::new().await;
    let effects = [
        Effect::Inside,
        send_to("example.com"),
        Effect::ChangeOutside,
    ];
    for effect in effects {
        let requested = test.request(effect).await;
        let pending = test.store.pending_approvals(NOW).await.unwrap();
        let shown = pending.last().unwrap();
        assert_eq!(shown, &requested);
        assert_eq!(shown.hash, shown.action.hash());
        assert!(shown.private);
        assert_eq!(shown.expires_at, NOW + 24 * HOUR);
    }
}

#[tokio::test]
async fn an_approval_works_once() {
    let test = Test::new().await;
    let approval = test.request(Effect::ChangeOutside).await;
    let early = test.consume(&approval, NOW).await;
    assert!(matches!(early, Err(ApprovalError::NotPending)));

    test.decide(&approval, Choice::AllowOnce, NOW)
        .await
        .unwrap();
    assert!(test.pending(NOW).await.is_empty());
    test.consume(&approval, NOW).await.unwrap();
    let again = test.consume(&approval, NOW).await;
    assert!(matches!(again, Err(ApprovalError::NotPending)));
    let decided_again = test.decide(&approval, Choice::AllowOnce, NOW).await;
    assert!(matches!(decided_again, Err(ApprovalError::NotPending)));
    assert_eq!(test.saved_arguments().await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_uses_at_the_same_time_give_one_success() {
    let test = Test::new().await;
    let approval = test.allowed().await;
    let uses: Vec<_> = (0..20)
        .map(|_| {
            let (store, approval) = (test.store.clone(), approval.clone());
            tokio::spawn(async move {
                store
                    .consume_approval(approval.id, &approval.action, NOW)
                    .await
                    .is_ok()
            })
        })
        .collect();
    let mut successes = 0;
    for one in uses {
        successes += i32::from(one.await.unwrap());
    }
    assert_eq!(successes, 1);
}

#[tokio::test]
async fn a_changed_action_is_refused() {
    let test = Test::new().await;
    let approval = test.allowed().await;
    let mut changed = approval.action.clone();
    changed.arguments.push(' ');
    let result = test
        .store
        .consume_approval(approval.id, &changed, NOW)
        .await;
    assert!(matches!(result, Err(ApprovalError::ActionChanged)));
    // The approval is no longer valid, not even for the original action.
    let original = test.consume(&approval, NOW).await;
    assert!(matches!(original, Err(ApprovalError::NotPending)));
    assert_eq!(test.saved_arguments().await, 0);
}

#[tokio::test]
async fn decide_needs_the_hash_that_was_shown() {
    let test = Test::new().await;
    let approval = test.request(Effect::ChangeOutside).await;
    let other = test.action(Effect::ChangeOutside).hash();
    let result = test
        .store
        .decide_approval(approval.id, other, Choice::AllowOnce, NOW)
        .await;
    assert!(matches!(result, Err(ApprovalError::ActionChanged)));
    assert_eq!(test.pending(NOW).await, [approval.id]);
}

#[tokio::test]
async fn a_row_changed_outside_the_app_is_not_valid() {
    let test = Test::new().await;
    let pending = test.request(Effect::ChangeOutside).await;
    let approved = test.allowed().await;
    let sql = "UPDATE approvals SET arguments = 'other'";
    Connection::open(test.dir.path().join("app.db"))
        .unwrap()
        .execute(sql, [])
        .unwrap();

    let shown = test.store.pending_approvals(NOW).await.unwrap();
    for hash in [pending.hash, shown[0].hash] {
        let result = test
            .store
            .decide_approval(pending.id, hash, Choice::AllowOnce, NOW)
            .await;
        assert!(matches!(result, Err(ApprovalError::ActionChanged)));
    }
    let result = test.consume(&approved, NOW).await;
    assert!(matches!(result, Err(ApprovalError::ActionChanged)));
}

#[tokio::test]
async fn an_unknown_approval_is_not_found() {
    let test = Test::new().await;
    let mut approval = test.request(Effect::ChangeOutside).await;
    approval.id = Id::new();
    let decided = test.decide(&approval, Choice::AllowOnce, NOW).await;
    assert!(matches!(decided, Err(ApprovalError::NotFound)));
    let consumed = test.consume(&approval, NOW).await;
    assert!(matches!(consumed, Err(ApprovalError::NotFound)));
}

#[tokio::test]
async fn old_requests_expire() {
    let test = Test::new().await;
    let on_time = test.request(Effect::ChangeOutside).await;
    let late = test.request(Effect::ChangeOutside).await;
    let forgotten = test.request(Effect::ChangeOutside).await;
    let day = 24 * HOUR;

    let decided = NOW + day - 1;
    test.decide(&on_time, Choice::AllowOnce, decided)
        .await
        .unwrap();
    for _ in 0..2 {
        let result = test.decide(&late, Choice::AllowOnce, NOW + day).await;
        assert!(matches!(result, Err(ApprovalError::Expired)));
    }
    // Listing also closes the ones that nobody touched.
    assert!(test.pending(NOW + day).await.is_empty());
    let result = test.decide(&forgotten, Choice::AllowOnce, NOW).await;
    assert!(matches!(result, Err(ApprovalError::Expired)));

    test.consume(&on_time, decided + 59_999).await.unwrap();
    assert_eq!(test.saved_arguments().await, 0);
}

#[tokio::test]
async fn an_approved_request_must_be_used_soon() {
    let test = Test::new().await;
    let approval = test.allowed().await;
    for now in [NOW + 60_000, NOW] {
        let result = test.consume(&approval, now).await;
        assert!(matches!(result, Err(ApprovalError::Expired)));
    }
}

#[tokio::test]
async fn denied_stays_denied() {
    let test = Test::new().await;
    let approval = test.request(Effect::ChangeOutside).await;
    test.decide(&approval, Choice::Deny, NOW).await.unwrap();
    let consumed = test.consume(&approval, NOW).await;
    assert!(matches!(consumed, Err(ApprovalError::NotPending)));
    let allowed = test.decide(&approval, Choice::AllowOnce, NOW).await;
    assert!(matches!(allowed, Err(ApprovalError::NotPending)));
    assert_eq!(test.saved_arguments().await, 0);
}

#[tokio::test]
async fn allow_domain_saves_only_that_host() {
    let test = Test::new().await;
    let host = Host::parse("example.com").unwrap();
    for _ in 0..2 {
        let approval = test.request(send_to("example.com")).await;
        test.decide(&approval, Choice::AllowDomain, NOW)
            .await
            .unwrap();
        test.consume(&approval, NOW).await.unwrap();
    }
    let hosts = test.store.allowed_hosts(test.project_id).await.unwrap();
    assert_eq!(hosts, [host]);
    let other = test.store.allowed_hosts(Id::new()).await.unwrap();
    assert!(other.is_empty());

    for effect in [Effect::ChangeOutside, Effect::Inside] {
        let approval = test.request(effect).await;
        let result = test.decide(&approval, Choice::AllowDomain, NOW).await;
        assert!(matches!(result, Err(ApprovalError::DomainNotApplicable)));
        assert_eq!(test.pending(NOW).await, [approval.id]);
        test.decide(&approval, Choice::Deny, NOW).await.unwrap();
    }
}

#[tokio::test]
async fn saving_domains_replaces_the_list() {
    let test = Test::new().await;
    let host = |text| Host::parse(text).unwrap();
    for hosts in [
        vec![host("b.com"), host("a.com"), host("a.com")],
        vec![host("b.com"), host("c.com")],
        vec![],
    ] {
        test.store
            .save_allowed_hosts(test.project_id, hosts.clone())
            .await
            .unwrap();
        let mut expected = hosts;
        expected.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        expected.dedup();
        let saved = test.store.allowed_hosts(test.project_id).await.unwrap();
        assert_eq!(saved, expected);
    }
    let unknown = test
        .store
        .save_allowed_hosts(Id::new(), vec![host("a.com")])
        .await;
    assert!(matches!(unknown, Err(StoreError::Sqlite(_))));
    assert_eq!(test.audit().await, ["user domains_saved"; 3]);
}

#[tokio::test]
async fn every_step_is_in_the_audit_log() {
    let test = Test::new().await;
    let approval = test.allowed().await;
    test.consume(&approval, NOW).await.unwrap();
    assert_eq!(
        test.audit().await,
        [
            "model approval_requested",
            "user approval_allowed",
            "harness approval_used"
        ]
    );

    let hash = *approval.hash.as_bytes();
    let id = approval.id.to_string();
    let matching: i64 = test
        .store
        .read(move |connection| {
            let sql = "SELECT count(*) FROM audit_log WHERE object_id = ?1 AND args_hash = ?2";
            Ok(connection.query_row(sql, (id, hash), |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(matching, 3);
    let intact = test.store.read(audit::verify).await.unwrap();
    assert_eq!(intact, Integrity::Intact { entries: 3 });
}

#[tokio::test]
async fn refused_steps_are_in_the_audit_log() {
    let test = Test::new().await;
    let denied = test.request(Effect::ChangeOutside).await;
    test.decide(&denied, Choice::Deny, NOW).await.unwrap();
    let domain = test.request(send_to("example.com")).await;
    test.decide(&domain, Choice::AllowDomain, NOW)
        .await
        .unwrap();
    let mut changed = domain.clone();
    changed.action.tool = "other".into();
    let _ = test.consume(&changed, NOW).await;
    let old = test.request(Effect::ChangeOutside).await;
    let _ = test.decide(&old, Choice::AllowOnce, NOW + 24 * HOUR).await;
    assert_eq!(
        test.audit().await,
        [
            "model approval_requested",
            "user approval_denied",
            "model approval_requested",
            "user approval_allowed_domain",
            "harness approval_changed",
            "model approval_requested",
            "harness approval_expired",
        ]
    );
}
