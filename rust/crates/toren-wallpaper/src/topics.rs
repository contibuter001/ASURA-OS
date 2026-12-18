use std::sync::{Arc,Mutex,mpsc};
#[derive(Clone,Default)] pub struct StateTopic { inner:Arc<Mutex<TopicState>> }
#[derive(Default)] struct TopicState { last:String,has:bool,subs:Vec<mpsc::SyncSender<String>> }
impl StateTopic {
    pub fn publish(&self,line:String){let mut s=self.inner.lock().unwrap();if s.has&&s.last==line{return;}s.last=line.clone();s.has=true;s.subs.retain(|tx|match tx.try_send(line.clone()){Ok(())=>true,Err(mpsc::TrySendError::Full(_))=>true,Err(mpsc::TrySendError::Disconnected(_))=>false});}
    pub fn subscribe(&self)->(Option<String>,mpsc::Receiver<String>){let(tx,rx)=mpsc::sync_channel(16);let mut s=self.inner.lock().unwrap();let last=if s.has{Some(s.last.clone())}else{None};s.subs.push(tx);(last,rx)}
}
#[derive(Clone,Default)] pub struct EventHub { inner:Arc<Mutex<Vec<mpsc::SyncSender<String>>>> }
impl EventHub {pub fn publish(&self,line:String){let mut s=self.inner.lock().unwrap();s.retain(|tx|match tx.try_send(line.clone()){Ok(())=>true,Err(mpsc::TrySendError::Full(_))=>true,Err(mpsc::TrySendError::Disconnected(_))=>false});}pub fn subscribe(&self)->mpsc::Receiver<String>{let(tx,rx)=mpsc::sync_channel(64);self.inner.lock().unwrap().push(tx);rx}}
