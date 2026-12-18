use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use toren_hardware::{lint, probe, quirks, report, r#match as matching};

fn hardware() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../system/hardware") }
fn fixture(name:&str)->probe::Fs { probe::Fs::new(hardware().join("probe/testdata").join(name)).unwrap() }

#[test]
fn go_fuzz_seed_invariants_for_edid_usb_and_alias_globs() {
    let mut seeds=vec![Vec::new(),vec![0],vec![0;128],vec![0;256],vec![0,255]];
    seeds.push([vec![0,255],vec![0;126]].concat());
    seeds.push([vec![0x12,0x34,255,255,255,255,255,0],vec![0;120]].concat());
    for block in seeds {if let Ok(i)=probe::parse_edid(&block){assert!(i.refresh_hz>=0.0);assert!(i.width>=0&&i.height>=0);assert!(i.monitor_name.len()<=13);assert!(i.manufacturer.is_empty()||(i.manufacturer.len()==3&&i.manufacturer.bytes().all(|b|b.is_ascii_uppercase())));}}
    for name in ["usb1","1-0:1.0","3-10.2:1.0","garbage","","-",":","1-","usb","-12000000000000000000000"] {let t=probe::parse_usb_name(name);if t.is_root_hub{assert_eq!(t.depth,0)}}
    let rules=[probe::AliasRule{pattern:"pci:v00008086d000046A6sv*sd*bc03sc00i00".into(),module:"i915".into()},probe::AliasRule{pattern:"pci:v*".into(),module:"drm".into()}];
    let got=probe::candidate_modules("pci:v00008086d000046A6sv00001043sd00008762bc03sc00i00",&rules);assert_eq!(got,vec!["drm","i915"]);
    assert!(probe::candidate_modules("",&rules).is_empty());assert!(probe::candidate_modules("x",&[]).is_empty());
}

#[test]
fn modules_fallback_and_sorted_module_directory() {
    let root=std::env::temp_dir().join(format!("toren-modules-{}",std::process::id()));let _=fs::remove_dir_all(&root);fs::create_dir_all(root.join("module/zmod")).unwrap();fs::create_dir_all(root.join("module/amod")).unwrap();
    let fs0=probe::Fs::new(&root).unwrap();assert_eq!(probe::modules(&fs0).unwrap(),vec!["amod","zmod"]);
    fs::remove_dir_all(root.join("module")).unwrap();fs::write(root.join("modules.txt"),"#comment\nfirst 0 0 - Live 0\nsecond 1 2 - Live 0\n").unwrap();assert_eq!(probe::modules(&fs0).unwrap(),vec!["first","second"]);let _=fs::remove_dir_all(root);
}

#[test]
fn vm_oem_dmi_and_unbound_gpu_facts() {
    let vm=probe::dmi(&fixture("vm-oem")).unwrap();assert!(vm.present);assert_eq!(vm.sys_vendor,"To Be Filled By O.E.M.");
    let devices=probe::pci(&fixture("hybrid-no-drivers"),&[]).unwrap();let displays=devices.iter().filter(|d|d.is_display()).collect::<Vec<_>>();assert_eq!(displays.len(),2);assert!(displays.iter().all(|d|d.driver.is_empty()));
}

#[test]
fn match_missing_any_conflict_and_resolution_explanations() {
    let machine=matching::Machine::new([("sys_vendor".to_owned(),"ASUS".to_owned())].into_iter().collect());
    let mut profile=matching::Profile{id:"one".into(),tier:matching::Tier::CommunityConfirmed,r#match:matching::Match{sys_vendor:"asus".into(),product_name:"model".into(),..Default::default()},..Default::default()};
    assert!(!matching::match_profile(&machine,&profile).0);
    profile.r#match.product_name="*".into();assert!(matching::match_profile(&machine,&profile).0);
    let result=matching::resolve(&machine,&[profile.clone()]);assert_eq!(result.matched_fields,vec!["sys_vendor","product_name"]);assert!(result.unconstrained_fields.contains(&"bios_date".to_owned()));
    let mut other=profile.clone();other.id="two".into();other.firmware.packages=vec!["pkg".into()];let mut first=profile;first.firmware.packages=vec![];let result=matching::resolve(&machine,&[first,other]);assert!(result.conflict.unwrap().keys.contains(&"firmware.packages".to_owned()));
    let no_match=matching::resolve(&machine,&[]);assert_eq!(no_match.tier,matching::Tier::BestEffort);assert_eq!(no_match.kernel,"generic");
}

#[test]
fn lint_load_dir_and_parser_regressions() {
    let dir=hardware().join("profiles");assert!(lint::load_dir(dir).unwrap().is_empty());
    let p=lint::parse_profile(b"version: 1\nid: valid-id\nlicense: GPL-3.0\ntier: 2\nmatch:\n  product_name: \"GPU#1\" # comment\nkernel: hwe\nfirmware:\n  packages: [one, \"two,three\"]\n","valid-id.yaml");
    assert_eq!(p.r#match["product_name"],"GPU#1");assert_eq!(p.firmware_packages,vec!["one","\"two","three\""]);
    let p=lint::parse_profile(b"id: x\nlicense: GPL-3.0\ntier: 2\nmatch:\n  sys_vendor: x\nkernel: mystery\n","x.yaml");assert!(lint::lint(&p).iter().any(|f|f.rule=="profile/kernel-unknown"));
    let a=lint::parse_profile(b"match:\n  sys_vendor: one\n","a.yaml");let b=lint::parse_profile(b"match:\n  sys_vendor: two\n","b.yaml");assert!(lint::lint_database(&[a,b]).is_empty());
}

#[test]
fn quirks_patterns_are_exact_for_modules_and_laptop_chassis_overlap() {
    assert!(quirks::is_laptop_chassis("Convertible"));assert!(!quirks::is_laptop_chassis("desktop"));
    assert!(quirks::match_field_pattern("ThinkPad","ThinkPad T14 Gen 3"));assert!(!quirks::match_field_pattern("ThinkPad T14","ThinkPad"));
    let mut a=quirks::QuirkDef::default();a.layer=quirks::Layer::Model;a.r#match.chassis="laptop".into();
    let mut b=quirks::QuirkDef::default();b.layer=quirks::Layer::Vendor;b.r#match.chassis="notebook".into();assert!(quirks::can_coexist(&a,&b));
    let def=quirks::QuirkDef{r#match:quirks::QuirkMatch{module:vec!["hid".into()],..Default::default()},..Default::default()};
    let (matched,_)=quirks::match_quirk(&def,&Default::default(),&[],&[],&Default::default(),&["hid_sensor_hub".into()]);assert!(!matched);
}

#[test]
fn report_defaults_to_text_rejects_unknown_format_and_handles_unknown_kernel() {
    let empty=report::Input::default();assert!(report::render(&empty,report::Options{format:report::Format::Profile,deep:false}).unwrap_err().contains("no identity"));
    assert!(report::render(&report_input_for_profile(),report::Options{format:report::Format("xml"),deep:false}).unwrap_err().contains("unknown format"));
    let input=report_input_for_profile();let out=String::from_utf8(report::render(&input,report::Options{format:report::Format::Profile,deep:false}).unwrap()).unwrap();assert!(!out.contains("kernel: hwe\n"));assert!(out.contains("detection could not determine"));
}
fn report_input_for_profile()->report::Input {let dmi=probe::dmi(&fixture("hybrid-laptop")).unwrap();report::Input{dmi,kernel_flavour:"unknown".into(),..Default::default()}}

#[test]
fn match_all_specificity_tie_breaks_and_reports_losers() {
    let mut fields=BTreeMap::new();
    for (k,v) in [("sys_vendor","ASUSTeK COMPUTER INC."),("product_name","ASUS TUF Gaming F15"),("product_family","ASUS TUF Gaming F15"),("product_sku","FX507ZC4"),("board_name","FX507ZC4"),("board_version","1.0"),("chassis_type","notebook"),("bios_date","12/03/2024")] {fields.insert(k.into(),v.into());}
    let machine=matching::Machine::new(fields);
    let profile=|id:&str,tier,mt:matching::Match|matching::Profile{id:id.into(),tier,r#match:mt,..Default::default()};
    let one=profile("a-one",matching::Tier::Verified,matching::Match{sys_vendor:"ASUSTeK COMPUTER INC.".into(),..Default::default()});
    let three=profile("b-three",matching::Tier::Verified,matching::Match{sys_vendor:"ASUSTeK COMPUTER INC.".into(),product_name:"ASUS TUF Gaming F15".into(),product_family:"ASUS TUF Gaming F15".into(),..Default::default()});
    assert_eq!(matching::resolve(&machine,&[one.clone(),three]).profile_id,"b-three");
    let identity=profile("identity",matching::Tier::Verified,matching::Match{sys_vendor:"ASUSTeK COMPUTER INC.".into(),product_name:"ASUS TUF Gaming F15".into(),..Default::default()});
    let narrow=profile("narrow",matching::Tier::Verified,matching::Match{sys_vendor:"ASUSTeK COMPUTER INC.".into(),product_name:"ASUS TUF Gaming F15".into(),board_name:"FX507ZC4".into(),chassis_type:"notebook".into(),..Default::default()});
    assert_eq!(matching::resolve(&machine,&[identity.clone(),narrow]).profile_id,"narrow");
    let no_date=profile("a",matching::Tier::Verified,matching::Match{sys_vendor:"ASUSTeK COMPUTER INC.".into(),board_name:"FX507ZC4".into(),..Default::default()});
    let date=profile("z",matching::Tier::Verified,matching::Match{sys_vendor:"ASUSTeK COMPUTER INC.".into(),board_name:"FX507ZC4".into(),bios_date:">=2024-01-01".into(),..Default::default()});
    assert_eq!(matching::resolve(&machine,&[no_date,date]).profile_id,"z");
    let lex_a=profile("alpha",matching::Tier::Verified,matching::Match{sys_vendor:"ASUSTeK COMPUTER INC.".into(),..Default::default()});
    let lex_z=profile("zebra",matching::Tier::Verified,matching::Match{sys_vendor:"ASUSTeK COMPUTER INC.".into(),..Default::default()});
    let resolved=matching::resolve(&machine,&[lex_z,lex_a]);assert_eq!(resolved.profile_id,"alpha");assert_eq!(resolved.also_matched.len(),1);assert_eq!(resolved.also_matched[0].id,"zebra");
    assert!(matching::compare_bios_date("12/03/2024","=2024-12-03").is_err());
    assert!(matching::compare_bios_date("12/03/2024",">=+024-12-03").is_err());
}

#[test]
fn redaction_duplicate_policy_and_short_hostname() {
    let mut context=toren_hardware::redact::Context::default();
    context.raw_dmi.insert("board_vendor".into(),"Acme Corp".into());
    context.raw_dmi.insert("chassis_vendor".into(),"Acme Corp".into());
    context.raw_dmi.insert("board_serial".into(),"ASSET-SECRET".into());
    assert!(toren_hardware::redact::verify(b"board_vendor: Acme Corp",&context).is_empty());
    let findings=toren_hardware::redact::verify(b"board_vendor: Acme Corp\nserial: ASSET-SECRET",&context);
    assert!(findings.iter().any(|f|f.rule=="unclassified-dmi-field"));
    context.hostname="vm".into();
    assert!(toren_hardware::redact::verify(b"overview of system",&context).is_empty());
    assert!(toren_hardware::redact::verify(b"hostname: vm",&context).iter().any(|f|f.rule=="hostname"));
    assert!(toren_hardware::redact::verify(b"fe80::",&toren_hardware::redact::Context::default()).is_empty());
}
