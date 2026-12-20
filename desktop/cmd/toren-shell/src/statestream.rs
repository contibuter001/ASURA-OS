use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

struct SubInner {
    frames: VecDeque<Vec<u8>>,
    done: bool,
}

pub struct TopicSubscriber {
    inner: Mutex<SubInner>,
    cv: Condvar,
    depth: usize,
}

impl TopicSubscriber {
    fn new(depth: usize) -> Self {
        Self {
            inner: Mutex::new(SubInner {
                frames: VecDeque::new(),
                done: false,
            }),
            cv: Condvar::new(),
            depth,
        }
    }

    pub fn stop(&self) {
        let mut g = self.inner.lock().unwrap();
        g.done = true;
        self.cv.notify_all();
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Option<Vec<u8>> {
        let mut g = self.inner.lock().unwrap();
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if let Some(f) = g.frames.pop_front() {
                self.cv.notify_one();
                return Some(f);
            }
            if g.done {
                return None;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return None;
            }
            let (gg, _) = self.cv.wait_timeout(g, deadline - now).unwrap();
            g = gg;
        }
    }

    pub fn try_recv(&self) -> Option<Vec<u8>> {
        let mut g = self.inner.lock().unwrap();
        let f = g.frames.pop_front();
        if f.is_some() {
            self.cv.notify_one();
        }
        f
    }

    fn push_coalesced(&self, frame: Vec<u8>) {
        let mut g = self.inner.lock().unwrap();
        if g.done {
            return;
        }
        if g.frames.len() >= self.depth {
            g.frames.pop_front();
        }
        if g.frames.len() < self.depth {
            g.frames.push_back(frame);
            self.cv.notify_one();
        }
    }

    fn push_ordered(&self, frame: Vec<u8>) {
        let mut g = self.inner.lock().unwrap();
        while g.frames.len() >= self.depth && !g.done {
            g = self.cv.wait(g).unwrap();
        }
        if g.done {
            return;
        }
        g.frames.push_back(frame);
        self.cv.notify_one();
    }
}

pub struct StateTopic {
    inner: Mutex<TopicInner>,
    ordered: bool,
}

struct TopicInner {
    subs: Vec<Arc<TopicSubscriber>>,
    last: Option<Vec<u8>>,
}

impl StateTopic {
    pub fn new_state() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(TopicInner {
                subs: Vec::new(),
                last: None,
            }),
            ordered: false,
        })
    }

    pub fn new_event() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(TopicInner {
                subs: Vec::new(),
                last: None,
            }),
            ordered: true,
        })
    }

    pub fn subscribe(&self) -> Arc<TopicSubscriber> {
        let depth = if self.ordered { 64 } else { 1 };
        let sub = Arc::new(TopicSubscriber::new(depth));
        let mut g = self.inner.lock().unwrap();
        if !self.ordered {
            if let Some(last) = &g.last {
                sub.push_coalesced(last.clone());
            }
        }
        g.subs.push(sub.clone());
        sub
    }

    pub fn unsubscribe(&self, sub: &Arc<TopicSubscriber>) {
        let mut g = self.inner.lock().unwrap();
        g.subs.retain(|s| !Arc::ptr_eq(s, sub));
        drop(g);
        sub.stop();
    }

    pub fn empty(&self) -> bool {
        self.inner.lock().unwrap().subs.is_empty()
    }

    pub fn has_subscribers(&self) -> bool {
        !self.empty()
    }

    pub fn publish(&self, frame: Vec<u8>) {
        let mut g = self.inner.lock().unwrap();
        if !self.ordered {
            if g.last.as_ref() == Some(&frame) {
                return;
            }
        }
        g.last = Some(frame.clone());
        let subs = g.subs.clone();
        let ordered = self.ordered;
        drop(g);
        for sub in subs {
            if ordered {
                sub.push_ordered(frame.clone());
            } else {
                sub.push_coalesced(frame.clone());
            }
        }
    }
}

pub type CallFunc = Arc<dyn Fn(Value) -> Result<Value, String> + Send + Sync>;

pub fn call_id(raw: &Value) -> Option<Value> {
    raw.get("id").cloned()
}

pub fn call_reply(id: Option<Value>, result: Option<Value>, err: Option<String>) -> String {
    let mut reply = Map::new();
    reply.insert("ok".into(), json!(err.is_none()));
    if let Some(id) = id {
        reply.insert("id".into(), id);
    }
    if let Some(e) = err {
        reply.insert("error".into(), json!(e));
    } else if let Some(r) = result {
        reply.insert("result".into(), r);
    }
    serde_json::to_string(&Value::Object(reply))
        .unwrap_or_else(|_| r#"{"ok":false,"error":"reply marshal failed"}"#.into())
}

pub fn parse_call_line(line: &str) -> (String, Value) {
    let rest = line.strip_prefix("call ").unwrap_or(line).trim();
    if let Some(sp) = rest.find(' ') {
        let method = rest[..sp].to_string();
        let raw = rest[sp + 1..].trim();
        let val = if raw.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(raw).unwrap_or(Value::Null)
        };
        (method, val)
    } else {
        (rest.to_string(), Value::Null)
    }
}

pub struct CallTable {
    inner: Mutex<HashMap<String, CallFunc>>,
}

impl CallTable {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }

    pub fn register(&self, method: &str, f: CallFunc) {
        self.inner.lock().unwrap().insert(method.to_string(), f);
    }

    pub fn get(&self, method: &str) -> Option<CallFunc> {
        self.inner.lock().unwrap().get(method).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn event_topic_preserves_burst_order() {
        let topic = StateTopic::new_event();
        let sub = topic.subscribe();
        let t2 = topic.clone();
        let published = thread::spawn(move || {
            for i in 0..100 {
                t2.publish(i.to_string().into_bytes());
            }
        });
        for want in 0..100 {
            let frame = sub
                .recv_timeout(Duration::from_secs(5))
                .unwrap_or_else(|| panic!("timed out waiting for event {want}"));
            assert_eq!(String::from_utf8_lossy(&frame), want.to_string());
        }
        published.join().unwrap();
        topic.unsubscribe(&sub);
    }

    #[test]
    fn event_topic_retains_identical_events() {
        let topic = StateTopic::new_event();
        let sub = topic.subscribe();
        topic.publish(b"same".to_vec());
        topic.publish(b"same".to_vec());
        for i in 0..2 {
            let frame = sub
                .recv_timeout(Duration::from_secs(5))
                .unwrap_or_else(|| panic!("timed out waiting for duplicate event {i}"));
            assert_eq!(frame, b"same");
        }
        topic.unsubscribe(&sub);
    }

    #[test]
    fn event_topic_does_not_replay_before_subscription() {
        let topic = StateTopic::new_event();
        topic.publish(b"old".to_vec());
        let sub = topic.subscribe();
        topic.publish(b"new".to_vec());
        let frame = sub
            .recv_timeout(Duration::from_secs(5))
            .expect("timed out waiting for new event");
        assert_eq!(frame, b"new");
        topic.unsubscribe(&sub);
    }
}
