//! 用同一份本地会话核对两种协议实际发出的历史、摘要前缀和上下文字节。
#![cfg(all(feature = "openai", feature = "deepseek"))]

use serde_json::Value;
use yuki_agent_core::{Conversation, Limits};
use yuki_agent_providers::{Effort, Error, Options, Tool, deepseek, exchange_bytes, openai};

const QUERY: &str = "现在？";

fn messages(history: &[(String, String)], summary: bool) -> Result<Vec<Value>, Error> {
    let options = Options {
        history,
        effort: Effort::High,
        ..Options::default()
    };
    let tool = || {
        Some(Tool {
            name: "lookup",
            description: "查询",
            parameters: r#"{"type":"object"}"#,
        })
    };
    let (open, deep) = if summary {
        (
            openai::encode_summary("m", options),
            deepseek::encode_summary("m", options),
        )
    } else {
        (
            openai::encode("m", QUERY, tool(), None, options),
            deepseek::encode("m", QUERY, tool(), None, options),
        )
    };
    assert_eq!(open.as_ref().err(), deep.as_ref().err());
    let open: Value = serde_json::from_slice(&open?).map_err(|_| Error::Protocol)?;
    let deep: Value = serde_json::from_slice(&deep?).map_err(|_| Error::Protocol)?;
    assert_eq!(open["input"], deep["messages"]);
    open["input"].as_array().cloned().ok_or(Error::Protocol)
}

#[test]
fn exact_limit_and_oversized_exchange_use_encoded_content() -> Result<(), Error> {
    let budget = Limits::default().context - QUERY.len();
    let mut pair = ("问\n".into(), "🌱\0\t\n\\\"".to_owned());
    pair.1.push_str(&"a".repeat(budget - exchange_bytes(&pair)));
    let wire = messages(std::slice::from_ref(&pair), false)?;
    // 上下文按请求内的消息文本计量，包含回答引用，不含外层 JSON 的结构和二次转义。
    let mut bytes = 0;
    for item in wire {
        bytes += item["content"].as_str().ok_or(Error::Protocol)?.len();
    }
    assert_eq!(bytes, Limits::default().context);
    pair.1.push('x');
    assert_eq!(
        messages(std::slice::from_ref(&pair), false),
        Err(Error::Limit)
    );

    let mut chat = Conversation::<3>::default();
    chat.record(Some(("old".into(), "old".into())), None);
    chat.record(Some(pair), None);
    chat.record(Some(("recent".into(), "ok".into())), None);
    let (copy, report) = chat.bounded_with_report(budget, exchange_bytes);
    assert_eq!(report.dropped_turns, 2);
    let sent = messages(&copy.history().cloned().collect::<Vec<_>>(), false)?;
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0]["content"], "recent");
    assert_eq!(chat.history().count(), 3);
    Ok(())
}

#[test]
fn summary_only_replaces_authorized_prefix_until_expiry() -> Result<(), Error> {
    let mut chat = Conversation::<4>::default();
    chat.record(Some(("old".into(), "a".repeat(100))), None);
    chat.record(None, None);
    chat.record(Some(("recent".into(), "b".into())), None);
    chat.record(Some(("last".into(), "c".into())), Some(80));
    let budget = Limits::default().context - QUERY.len();
    let (mut copy, report) = chat.bounded_with_report(budget, exchange_bytes);
    assert_eq!(report.non_replayable_turns, 1);
    let send =
        |chat: &Conversation<4>| messages(&chat.history().cloned().collect::<Vec<_>>(), false);
    let before = send(&chat)?;
    assert_eq!(before.len(), 7);
    assert_eq!(before[0]["content"], "old");
    assert!(copy.compact(100, budget, exchange_bytes, |prefix| {
        let summary = messages(prefix, true)?;
        assert_eq!(summary.len(), 3);
        assert_eq!(summary[..2], before[..2]);
        Ok("摘要".into())
    })?);
    let after = send(&copy)?;
    assert_eq!(after[2..], before[2..]);
    assert!(
        after[1]["content"]
            .as_str()
            .is_some_and(|s| s.contains("摘要"))
    );
    copy.record(None, None);
    assert_eq!(send(&copy)?, before[2..]);
    assert_eq!(send(&chat)?, before);
    Ok(())
}
