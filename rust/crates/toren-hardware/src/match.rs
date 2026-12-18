use std::collections::BTreeMap;

#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
#[repr(i32)] pub enum Tier { Verified=1, CommunityConfirmed=2, BestEffort=3 }
impl Default for Tier {fn default()->Self{Self::BestEffort}}
pub const ANY_MATCH:&str="*";

#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub struct Match {pub sys_vendor:String,pub product_name:String,pub product_version:String,pub product_family:String,pub product_sku:String,pub board_vendor:String,pub board_name:String,pub board_version:String,pub chassis_type:String,pub bios_vendor:String,pub bios_version:String,pub bios_date:String}
#[derive(Clone,Debug,Default,PartialEq,Eq)] pub struct Gpu {pub discrete:String,pub integrated:String,pub hybrid_mux:bool}
#[derive(Clone,Debug,Default,PartialEq,Eq)] pub struct Firmware {pub packages:Vec<String>,pub microcode:Vec<String>}
#[derive(Clone,Debug,Default,PartialEq,Eq)] pub struct Profile {pub id:String,pub tier:Tier,pub r#match:Match,pub kernel:String,pub gpu:Gpu,pub firmware:Firmware}
#[derive(Clone,Debug,Default,PartialEq,Eq)] pub struct Machine {pub fields:BTreeMap<String,String>,pub detected_at:Option<String>,pub digest:String}
impl Machine {pub fn new(fields:BTreeMap<String,String>)->Self{Self{fields:fields.into_iter().map(|(k,v)|(k,normalize(&v))).collect(),..Self::default()}}}
pub fn normalize(value:&str)->String{value.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,PartialOrd,Ord)] pub struct Specificity{pub identity:i32,pub narrowing:i32,pub comparator:i32}
#[derive(Clone,Debug,PartialEq,Eq)] pub struct Candidate{pub id:String,pub tier:Tier,pub specificity:Specificity,pub matched:Vec<String>,pub profile:Profile}
#[derive(Clone,Debug,PartialEq,Eq)] pub struct Conflict{pub profiles:Vec<String>,pub keys:Vec<String>}
#[derive(Clone,Debug,Default,PartialEq,Eq)] pub struct Resolution{pub profile_id:String,pub tier:Tier,pub reason:String,pub kernel:String,pub matched_fields:Vec<String>,pub unconstrained_fields:Vec<String>,pub also_matched:Vec<Candidate>,pub conflict:Option<Conflict>,pub no_dmi:bool}

pub fn resolve(machine:&Machine,db:&[Profile])->Resolution {
    if !machine_has_dmi(machine){let mut r=fallback();r.no_dmi=true;r.reason="dmi unavailable; this machine has no SMBIOS table, so no profile can be claimed. Installed the conservative tier 3 defaults.".into();return r;}
    let candidates=db.iter().filter_map(|p|{let (ok,fields)=match_profile(machine,p);if !ok{return None}Some(Candidate{id:p.id.clone(),tier:p.tier,specificity:specificity_of(p,&fields),matched:fields,profile:p.clone()})}).collect::<Vec<_>>();
    if candidates.is_empty(){let mut r=fallback();r.reason="no profile matches this machine. Installed the conservative tier 3 defaults: the generic kernel and the full firmware bundle.".into();return r;}
    let (winner,losers)=rank(candidates.clone());
    if let Some(conflict)=detect_conflict(&candidates,&winner){let mut r=fallback();r.reason="conflict: two profiles match this machine equally well and disagree on what to install. Chose neither.".into();r.conflict=Some(conflict);r.also_matched=losers.into_iter().filter(|c|c.id!=r.profile_id).collect();return r;}
    Resolution{profile_id:winner.id.clone(),tier:winner.tier,kernel:winner.profile.kernel.clone(),matched_fields:winner.matched.clone(),unconstrained_fields:unconstrained_fields(&winner.profile),also_matched:losers.into_iter().filter(|c|c.id!=winner.id).collect(),..Resolution::default()}
}
fn fallback()->Resolution{Resolution{tier:Tier::BestEffort,kernel:"generic".into(),..Resolution::default()}}

pub fn match_profile(machine:&Machine,p:&Profile)->(bool,Vec<String>){let mut matched=Vec::new();for (name,value) in field_pairs(&p.r#match){let pv=normalize(value);if pv.is_empty(){continue}if pv==ANY_MATCH{matched.push(name.to_owned());continue}let Some(mv)=machine.fields.get(name) else{return(false,Vec::new())};if mv.is_empty(){return(false,Vec::new())}let ok=if name=="bios_date"{compare_bios_date(mv,&pv).unwrap_or(false)}else{mv==&pv};if !ok{return(false,Vec::new())}matched.push(name.to_owned());}if matched.is_empty(){(false,Vec::new())}else{(true,matched)}}
fn field_pairs(m:&Match)->[(&'static str,&str);12]{[("sys_vendor",&m.sys_vendor),("product_name",&m.product_name),("product_version",&m.product_version),("product_family",&m.product_family),("product_sku",&m.product_sku),("board_vendor",&m.board_vendor),("board_name",&m.board_name),("board_version",&m.board_version),("chassis_type",&m.chassis_type),("bios_vendor",&m.bios_vendor),("bios_version",&m.bios_version),("bios_date",&m.bios_date)]}
fn specificity_of(p:&Profile,matched:&[String])->Specificity{let mut s=Specificity::default();for (n,v) in field_pairs(&p.r#match){if !matched.iter().any(|x|x==n)||normalize(v)==ANY_MATCH{continue}if ["sys_vendor","product_name","product_version","product_family","board_name"].contains(&n){s.identity+=1}else if ["chassis_type","board_version","product_sku"].contains(&n){s.narrowing+=1}else if n=="bios_date"{s.comparator=1}}s}
fn unconstrained_fields(p:&Profile)->Vec<String>{field_pairs(&p.r#match).into_iter().filter(|(_,v)|v.is_empty()).map(|(n,_)|n.to_owned()).collect()}
fn rank(mut c:Vec<Candidate>)->(Candidate,Vec<Candidate>){c.sort_by(|a,b|a.tier.cmp(&b.tier).then_with(||b.specificity.identity.cmp(&a.specificity.identity)).then_with(||b.specificity.narrowing.cmp(&a.specificity.narrowing)).then_with(||b.specificity.comparator.cmp(&a.specificity.comparator)).then_with(||a.id.cmp(&b.id)));let mut iter=c.into_iter();let winner=iter.next().expect("candidate list must be nonempty");(winner,iter.collect())}
fn detect_conflict(c:&[Candidate],winner:&Candidate)->Option<Conflict>{let tied=c.iter().filter(|x|x.tier==winner.tier&&x.specificity==winner.specificity).collect::<Vec<_>>();if tied.len()<2{return None}let keys=actionable_disagreements(&tied);if keys.is_empty(){None}else{let mut profiles=tied.iter().map(|x|x.id.clone()).collect::<Vec<_>>();profiles.sort();Some(Conflict{profiles,keys})}}
fn actionable_disagreements(c:&[&Candidate])->Vec<String>{let first=&c[0].profile;let mut keys=Vec::new();for other in &c[1..]{let p=&other.profile;if p.kernel!=first.kernel{push_unique(&mut keys,"kernel")}if p.gpu.discrete!=first.gpu.discrete{push_unique(&mut keys,"gpu.discrete")}if p.gpu.integrated!=first.gpu.integrated{push_unique(&mut keys,"gpu.integrated")}if p.gpu.hybrid_mux!=first.gpu.hybrid_mux{push_unique(&mut keys,"gpu.hybrid_mux")}if sorted(&p.firmware.packages)!=sorted(&first.firmware.packages){push_unique(&mut keys,"firmware.packages")}if sorted(&p.firmware.microcode)!=sorted(&first.firmware.microcode){push_unique(&mut keys,"firmware.microcode")}}keys.sort();keys}
fn push_unique(v:&mut Vec<String>,s:&str){if !v.iter().any(|x|x==s){v.push(s.into())}}fn sorted(v:&[String])->Vec<String>{let mut x=v.to_vec();x.sort();x}
fn machine_has_dmi(m:&Machine)->bool{["sys_vendor","product_name","product_version","product_family"].iter().any(|k|m.fields.get(*k).map(|v|!v.is_empty()).unwrap_or(false))}

pub fn compare_bios_date(machine_value:&str,profile_value:&str)->Result<bool,String>{let m=parse_smbios_date(machine_value)?;let ops=[">=","<=","==",">","<","="];let op=ops.iter().find(|o|profile_value.starts_with(**o)).copied().ok_or_else(||format!("bios_date: {profile_value:?} has no comparator; expected one of >=, >, <=, <, =="))?;if op=="="{return Err("bios_date: unknown comparator \"=\"".into())}let operand=profile_value[op.len()..].trim();let p=parse_iso_date(operand)?;Ok(match op{">="=>m>=p,">"=>m>p,"<="=>m<=p,"<"=>m<p,"=="=>m==p,_=>false})}
fn parse_smbios_date(v:&str)->Result<(i32,u32,u32),String>{if v.len()!=10||v.as_bytes().get(2)!=Some(&b'/')||v.as_bytes().get(5)!=Some(&b'/')||!v.bytes().enumerate().all(|(i,b)|i==2||i==5||b.is_ascii_digit()){return Err(format!("bios_date: {v:?} is not MM/DD/YYYY"))}let m=v[0..2].parse().unwrap_or(0);let d=v[3..5].parse().unwrap_or(0);let y=v[6..10].parse().unwrap_or(0);valid_date(y,m,d).map(|_|(y,m,d)).ok_or_else(||format!("bios_date: invalid date {v:?}"))}
fn parse_iso_date(v:&str)->Result<(i32,u32,u32),String>{if v.len()!=10||v.as_bytes().get(4)!=Some(&b'-')||v.as_bytes().get(7)!=Some(&b'-')||!v.bytes().enumerate().all(|(i,b)|i==4||i==7||b.is_ascii_digit()){return Err(format!("bios_date: {v:?} is not an ISO date"))}let y=v[0..4].parse().unwrap_or(0);let m=v[5..7].parse().unwrap_or(0);let d=v[8..10].parse().unwrap_or(0);valid_date(y,m,d).map(|_|(y,m,d)).ok_or_else(||format!("bios_date: invalid ISO date {v:?}"))}
fn valid_date(y:i32,m:u32,d:u32)->Option<()>{if !(1..=12).contains(&m){return None}let leap=y%4==0&&(y%100!=0||y%400==0);let max=match m{2=>if leap{29}else{28},4|6|9|11=>30,_=>31};if d>=1&&d<=max{Some(())}else{None}}
