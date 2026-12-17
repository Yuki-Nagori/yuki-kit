//! 同一份手写离线对话。保留 TRACE 行供两个版本逐字节比较，不输出时钟或进程信息。
#![cfg(all(feature = "openai", feature = "deepseek"))]

use std::time::Instant;
use yuki_agent_core::{Action, End, Limits, ResponseId, Turn};
use yuki_agent_providers::{Effort, Error, Options, Tool, deepseek, openai};

#[derive(Clone, Copy, Debug)]
enum Provider {
    OpenAi,
    DeepSeek,
}

fn respond(
    provider: Provider,
    turn: &mut Turn,
    response: ResponseId,
    now: Instant,
    truncated: bool,
) -> Result<(), Error> {
    match provider {
        Provider::OpenAi => {
            let output = if response.round == 1 {
                r#"{"type":"function_call","id":"i","call_id":"k","name":"lookup","arguments":"{}","status":"completed"}"#
            } else {
                r#"{"type":"message","role":"assistant","id":"m","status":"completed","content":[{"type":"output_text","text":"答案🌱"}]}"#
            };
            let id = response.round;
            let stream = format!(
                "data: {{\"type\":\"response.created\",\"response\":{{\"id\":\"r{id}\"}}}}\r\n\r\n\
                 data: {{\"type\":\"response.completed\",\"response\":{{\"id\":\"r{id}\",\"status\":\"completed\",\"output\":[{output}]}}}}\r\n\r\n"
            );
            let mut decoder = openai::Decoder::new(response);
            let bytes = stream.as_bytes();
            for part in bytes[..bytes.len() - if truncated { 4 } else { 0 }].chunks(1) {
                decoder.push(turn, part, now)?;
            }
            decoder.eof(turn, now)
        }
        Provider::DeepSeek => {
            let body = if response.round == 1 {
                r#"{"object":"chat.completion","id":"r1","choices":[{"index":0,"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":[{"id":"k","type":"function","function":{"name":"lookup","arguments":"{}"}}]}}]}"#
            } else {
                r#"{"object":"chat.completion","id":"r2","choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":"答案🌱"}}]}"#
            };
            deepseek::deliver(
                &body.as_bytes()[..body.len() - usize::from(truncated)],
                turn,
                response,
                now,
            )?;
            Ok(())
        }
    }
}

fn next(turn: &mut Turn, now: Instant) -> Action<'_> {
    let Some(action) = turn.poll(now) else {
        panic!("缺少动作")
    };
    println!("TRACE {action:?}");
    action
}

fn sample(provider: Provider, turn: &mut Turn, now: Instant) -> Result<ResponseId, Error> {
    let Action::Sample {
        response,
        input,
        history,
    } = next(turn, now)
    else {
        panic!("缺少采样");
    };
    if response.round == 1 {
        assert!(history.is_empty());
    } else {
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].receipt, "17");
    }
    let tool = (response.round == 1).then_some(Tool {
        name: "lookup",
        description: "Lookup",
        parameters: r#"{"type":"object","properties":{},"additionalProperties":false}"#,
    });
    let encode = match provider {
        Provider::OpenAi => openai::encode,
        Provider::DeepSeek => deepseek::encode,
    };
    let body = encode(
        "model",
        input,
        tool,
        history.front(),
        Options {
            effort: Effort::High,
            ..Options::default()
        },
    )?;
    println!(
        "TRACE {}",
        std::str::from_utf8(&body).map_err(|_| Error::Protocol)?
    );
    Ok(response)
}

#[test]
fn offline_transcript() -> Result<(), Error> {
    let now = Instant::now();
    for provider in [Provider::OpenAi, Provider::DeepSeek] {
        for expected in [End::Success, End::Stopped, End::Timeout, End::ModelFailed] {
            println!("TRACE {provider:?} {expected:?}");
            let mut turn =
                Turn::new(7, "query", Limits::default(), now).map_err(|_| Error::Protocol)?;
            let first = sample(provider, &mut turn, now)?;
            respond(provider, &mut turn, first, now, false)?;
            let Action::Tool(call) = next(&mut turn, now) else {
                panic!("缺少工具调用")
            };
            assert_eq!(
                (&*call.name, &*call.args, &*call.key.id),
                ("lookup", "{}", "k")
            );
            let key = call.key.clone();
            let mut stale = key.clone();
            stale.response.turn += 1;
            turn.receipt(&stale, "stale", true, now);
            assert!(turn.poll(now).is_none());
            turn.receipt(&key, "1", false, now);
            assert!(turn.poll(now).is_none());
            if expected == End::Stopped {
                turn.stop();
            }
            let at = if expected == End::Timeout {
                now + Limits::default().duration
            } else {
                now
            };
            turn.receipt(&key, "7", true, at);
            if matches!(expected, End::Success | End::ModelFailed) {
                let second = sample(provider, &mut turn, at)?;
                assert_eq!(second.round, 2);
                let result = respond(
                    provider,
                    &mut turn,
                    second,
                    at,
                    expected == End::ModelFailed,
                );
                println!("TRACE {result:?}");
                if expected == End::ModelFailed {
                    assert_eq!(result, Err(Error::Disconnected));
                } else {
                    result?;
                }
            }
            assert!(matches!(next(&mut turn, at), Action::Finished(end) if end == expected));
            assert_eq!(
                turn.text(),
                if expected == End::Success {
                    "答案🌱"
                } else {
                    ""
                }
            );
            assert!(turn.poll(at).is_none());
        }
    }
    Ok(())
}
