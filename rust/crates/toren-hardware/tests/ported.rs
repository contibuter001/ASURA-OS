use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use toren_hardware::{lint, probe, quirks, redact, report, r#match as matching};

fn hardware() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../system/hardware") }
fn probe_fixture(name: &str) -> PathBuf { hardware().join("probe/testdata").join(name) }
fn fs_at(path: &Path) -> probe::Fs { probe::Fs::new(path).unwrap() }

#[test]
fn dmi_fixture_policy_and_bios_date_edges() {
    let d = probe::dmi(&fs_at(&probe_fixture("hybrid-laptop"))).unwrap();
    assert!(d.present);
    assert_eq!(d.sys_vendor, "ASUSTeK COMPUTER INC.");
    assert_eq!(d.product_name, "ASUS TUF Gaming F15 FX507ZC4_FX507ZC4");
    assert_eq!(d.product_version, "1.0");
    assert_eq!(d.product_family, "ASUS TUF Gaming F15");
    assert_eq!(d.product_sku, "FX507ZC4");
    assert_eq!(d.board_name, "FX507ZC4");
    assert_eq!(d.chassis_type, "notebook");
    assert_eq!(d.bios_date, "12/03/2024");
    assert!(!d.product_uuid_hash.is_empty());
    let carriers = format!("{} {} {} {}", d.sys_vendor, d.product_name, d.board_name, d.bios_version);
    for secret in ["N0ABCDE12345", "BOARDSERIAL9", "CHASSISSERIAL7", "ASSET-TAG-778899", "BOARD-ASSET-1122", "4C4C4544-0051-3810-8043-B9C04F503632"] { assert!(!carriers.contains(secret)); }
    for (raw, expected) in [("12/03/2024", Some((2024,12,3))), ("01/02/2024", Some((2024,1,2))), ("12/31/2023", Some((2023,12,31))), ("31/12/2023", None), ("2024-12-03", None), ("12/3/2024", None), ("02/29/2023", None), ("02/29/2024", Some((2024,2,29))), ("", None)] { assert_eq!(probe::parse_bios_date(raw).ok(), expected, "{raw}"); }
    assert_eq!(probe::chassis_type_name(35), Some("mini PC"));
    assert_eq!(probe::chassis_type_name(99), None);
}

#[test]
fn absent_probe_roots_and_acpi_device_tree_behavior() {
    assert!(probe::Fs::new("").is_err());
    let arm = fs_at(&probe_fixture("arm-board"));
    assert!(!probe::dmi(&arm).unwrap().present);
    assert!(probe::pci(&arm, &[]).unwrap().is_empty());
    let acpi = probe::acpi(&arm).unwrap();
    assert!(!acpi.present && acpi.tables.is_empty());
    let laptop = fs_at(&probe_fixture("hybrid-laptop"));
    let a = probe::acpi(&laptop).unwrap();
    assert!(a.present && a.fpdt_present && a.backlight_graphics);
    assert_eq!(a.default_mem_sleep, "s2idle");
    assert_eq!(a.platform_profile, "balanced");
    assert_eq!(a.platform_profile_choices.len(), 4);
    assert_eq!(probe::default_mem_sleep("s2idle"), "");
    assert_eq!(probe::default_mem_sleep("deep [s2idle]"), "s2idle");
    assert_eq!(probe::default_mem_sleep("[]"), "");
    let tree = probe::device_tree(&fs_at(&probe_fixture("arm-laptop"))).unwrap();
    assert!(tree.present);
    assert_eq!(tree.model, "Snapdragon X Elite Laptop");
    assert_eq!(probe::first_device_tree_string(b" board \0soc\0"), "board");
    assert_eq!(probe::device_tree_strings(b" board \0soc\0\0"), vec!["board", "soc"]);
    assert_eq!(tree.identity_fields()["product_name"], tree.model);
}

#[test]
fn pci_usb_and_aliases_are_deterministic() {
    let fs = fs_at(&probe_fixture("hybrid-laptop"));
    let rules = probe::alias_rules(fs.root().join("modules.alias")).unwrap();
    assert!(!rules.is_empty());
    let ds = probe::pci(&fs, &rules).unwrap();
    let igpu = ds.iter().find(|d| d.address == "0000:00:02.0").unwrap();
    assert!(igpu.is_display() && igpu.boot_vga);
    assert_eq!(igpu.driver, "xe");
    assert_eq!((igpu.vendor.as_str(), igpu.device.as_str()), ("0x8086", "0x46a6"));
    let dgpu = ds.iter().find(|d| d.address == "0000:01:00.0").unwrap();
    assert!(dgpu.is_display() && dgpu.driver.is_empty());
    // Go AliasRules also leaves the "alias " prefix in its parsed glob.
    let wifi = ds.iter().find(|d| d.address == "0000:00:14.3").unwrap();
    assert!(wifi.is_wireless() && wifi.is_network());
    assert!(ds.iter().any(|d| d.is_storage()));
    let custom = [
        probe::AliasRule { pattern: "pci:v00008086d*".into(), module: "xe".into() },
        probe::AliasRule { pattern: "pci:v00008086d*".into(), module: "i915".into() },
        probe::AliasRule { pattern: "pci:v[[[bad".into(), module: "bad".into() },
    ];
    assert_eq!(probe::candidate_modules("pci:v00008086d000046a6", &custom), vec!["i915", "xe"]);
    for (name,bus,port,intf,depth,hub) in [("usb1",1,0,0,0,true),("1-0:1.0",1,0,1,1,false),("1-1:1.0",1,1,1,1,false),("3-10.2:1.0",3,10,1,2,false),("3-10.2.1:1.0",3,10,1,3,false),("garbage",0,0,0,0,false)] {
        let t=probe::parse_usb_name(name); assert_eq!((t.bus,t.port,t.interface,t.depth,t.is_root_hub),(bus,port,intf,depth,hub));
    }
    let usb = probe::usb(&fs).unwrap();
    let fp = usb.iter().find(|d|d.name=="1-1:1.0").unwrap();
    assert_eq!((&*fp.id_vendor,&*fp.id_product,&*fp.manufacturer),("0c45","6366","Goodix"));
    assert!(fp.authorized); assert_eq!(fp.topology.port,1);
}

#[test]
fn edid_valid_panel_and_untrusted_blocks() {
    let fs=fs_at(&probe_fixture("hybrid-laptop"));
    let panels=probe::edid(&fs).unwrap();
    let p=panels.iter().find(|p|p.connector=="card0-eDP-1").unwrap();
    assert!(p.present&&p.internal); assert_eq!(p.manufacturer,"NCP"); assert_eq!(p.product_code,"f310");
    assert_eq!(p.monitor_name,"LM156LF-2F01"); assert_eq!((p.width,p.height),(1920,1080));
    assert!((59.9..=60.1).contains(&p.refresh_hz)); assert_eq!(p.internal_evidence,"eDP");
    assert_eq!(p.backlight_device,"intel_backlight");
    assert!(!panels.iter().find(|p|p.connector=="card0-HDMI-A-1").unwrap().present);
    let block=fs::read(probe_fixture("hybrid-laptop/class/drm/card0-eDP-1/edid")).unwrap();
    assert!(!probe::parse_edid(&block).unwrap().serial_token.is_empty());
    for n in [0,1,100,127,129,200] { let mut bad=block[..block.len().min(n)].to_vec(); bad.resize(n,0); assert!(probe::parse_edid(&bad).is_err()); }
    assert!(probe::parse_edid(&[0xab;128]).is_err());
}

#[test]
fn matching_tiers_conflicts_and_comparator_rules() {
    assert_eq!(matching::normalize("  ASUS\tComputer Inc. "),"asus computer inc.");
    let mut fields=BTreeMap::new(); fields.insert("sys_vendor".into(),"Vendor".into()); fields.insert("product_name".into(),"Book".into()); fields.insert("bios_date".into(),"12/03/2024".into());
    let machine=matching::Machine::new(fields);
    let mk=|id:&str,tier,product:&str,kernel:&str|matching::Profile{id:id.into(),tier,r#match:matching::Match{sys_vendor:"Vendor".into(),product_name:product.into(),..Default::default()},kernel:kernel.into(),..Default::default()};
    let broad=mk("broad",matching::Tier::CommunityConfirmed,"*","generic");
    let precise=mk("precise",matching::Tier::Verified,"Book","hwe");
    assert_eq!(matching::resolve(&machine,&[broad,precise]).profile_id,"precise");
    let a=mk("a",matching::Tier::CommunityConfirmed,"Book","hwe"); let b=mk("b",matching::Tier::CommunityConfirmed,"Book","oem");
    assert!(matching::resolve(&machine,&[a,b]).conflict.is_some());
    assert!(matching::compare_bios_date("12/03/2024",">=2024-12-03").unwrap());
    assert!(!matching::compare_bios_date("12/03/2024",">2024-12-03").unwrap());
    assert!(matching::compare_bios_date("31/12/2023",">=2020-01-01").is_err());
    assert!(matching::resolve(&matching::Machine::default(),&[]).no_dmi);
}

#[test]
fn profile_lint_parser_and_database_overlap() {
    let valid=b"version: 1\nid: asus-rog\nlicense: GPL-3.0\ntier: 2\nmatch:\n  sys_vendor: ASUS\n  product_name: ROG\nkernel: hwe\nfirmware:\n  packages: [linux-firmware-network]\n";
    assert!(lint::lint(&lint::parse_profile(valid,"asus-rog.yaml")).is_empty());
    let bad=b"id: Wrong Name\nlicense: GPL-3.0\ntier: 1\nmatch:\n  made_up: value\n  sys_vendor: \nkernel: 6.8.0-31-generic\nfirmware:\n  packages: [firmware-bad]\n  file: /lib/firmware/foo.bin\n# 00:11:22:33:44:55\n";
    let found=lint::lint(&lint::parse_profile(bad,"wrong.yaml")); let rules=found.iter().map(|f|f.rule.as_str()).collect::<Vec<_>>();
    for rule in ["profile/id-mismatch","profile/id-shape","profile/tier-claimed","profile/kernel-patch-pin","profile/match-unknown-field","profile/match-empty-value","profile/firmware-package-shape","profile/firmware-file","profile/mac-address"] { assert!(rules.contains(&rule),"missing {rule}: {rules:?}"); }
    assert_eq!(lint::strip_comment("value: \"a#b\" # comment"),"value: \"a#b\" ");
    let a=lint::parse_profile(b"id: a\nlicense: GPL-3.0\ntier: 2\nmatch:\n  sys_vendor: ASUS\nkernel: hwe\n","a.yaml");
    let b=lint::parse_profile(b"id: b\nlicense: GPL-3.0\ntier: 2\nmatch:\n  sys_vendor: ASUS\n  product_name: model\nkernel: hwe\n","b.yaml");
    assert_eq!(lint::lint_database(&[a.clone(),b]).len(),1); assert!(lint::run(&[]).is_err());
}

#[test]
fn quirk_parse_resolution_and_all_machine_fixtures() {
    let yaml=br#"id: test-hw
name: "Test Hardware"
layer: vendor
match:
  sys_vendor: TestVendor
  chassis: laptop
  pci:
    - "10de:*"
packages:
  - pkg1
files:
  udev:
    - target: /etc/rule
      content: |
        line one
        line two
      reason: test
      override: true
"#;
    let d=quirks::parse_quirk(yaml,"components/test.yaml").unwrap();
    assert_eq!(d.layer,quirks::Layer::Vendor); assert_eq!(d.r#match.pci,vec!["10de:*"]);
    assert_eq!(d.files[0].content,"line one\nline two\n"); assert!(d.files[0].override_file);
    let hw=hardware();let defs=quirks::load_quirks(hw.join("models"),hw.join("components")).unwrap();
    assert!(defs.len()>50); assert!(quirks::check_conflicts(&defs,hw.parent().unwrap()).is_empty());
    let root=hw.join("testdata/machines");let mut dirs=fs::read_dir(&root).unwrap().filter_map(Result::ok).filter(|e|e.file_type().map(|t|t.is_dir()).unwrap_or(false)).collect::<Vec<_>>();dirs.sort_by_key(|e|e.file_name());assert!(!dirs.is_empty());
    for e in dirs {let path=e.path();let expected:Vec<String>=serde_json::from_slice(&fs::read(path.join("expected_layers.json")).unwrap()).unwrap();let got=quirks::match_machine(&defs,&fs_at(&path)).unwrap().into_iter().map(|m|m.def.id).collect::<Vec<_>>();assert_eq!(got,expected,"{}",path.display());}
}

#[test]
fn redaction_tokens_sha_sweep_and_salt_round_trip() {
    let salt=redact::Salt([7;32]);assert_eq!(redact::token(salt,"serial",""),"");assert_eq!(redact::token(salt,"serial","x"),redact::token(salt,"serial","x"));assert_ne!(redact::token(salt,"serial","x"),redact::token(salt,"uuid","x"));assert_ne!(redact::token(salt,"serial","x"),redact::token(redact::Salt([8;32]),"serial","x"));assert_eq!(&redact::sha256(b"abc")[..4],&[0xba,0x78,0x16,0xbf]);
    let mut c=redact::Context::default();c.raw_dmi.insert("product_serial".into(),"SERIAL-CANARY".into());c.hostname="host-c".into();c.machine_ids.push("machineid".into());c.raw_serials.push("RAW-USB".into());
    let f=redact::verify(b"SERIAL-CANARY fe80::1 00:11:22:33:44:55 /home/alice host-c machineid RAW-USB",&c);
    for r in ["unclassified-dmi-field","ipv6-link-local","mac-address","home-directory","hostname","machine-id","raw-serial"] {assert!(f.iter().any(|x|x.rule==r),"{r}: {f:?}");}
    assert!(!redact::refusal(&f).contains("SERIAL-CANARY"));
    let mut safe=redact::Context::default();safe.allowed_identifiers.push("0x0011:0x2233".into());assert!(redact::verify(b"0011:2233",&safe).is_empty());
    let path=std::env::temp_dir().join(format!("toren-hardware-salt-{}",std::process::id()));fs::remove_file(&path).ok();let a=redact::load_or_create_salt(&path).unwrap();let b=redact::load_or_create_salt(&path).unwrap();assert_eq!(a.0,b.0);fs::write(&path,"bad\n").unwrap();assert!(redact::load_or_create_salt(&path).is_err());fs::remove_file(path).ok();
}

fn report_input()->report::Input {
    let fs=fs_at(&probe_fixture("hybrid-laptop"));let dmi=probe::dmi(&fs).unwrap();let rules=probe::alias_rules(fs.root().join("modules.alias")).unwrap();let pci=probe::pci(&fs,&rules).unwrap();let usb=probe::usb(&fs).unwrap();let acpi=probe::acpi(&fs).unwrap();let edid=probe::edid(&fs).unwrap();let raw=probe::read_all_raw_dmi(&fs).unwrap();
    let allowed=pci.iter().map(|d|format!("{}:{}",d.vendor,d.device)).chain(usb.iter().map(|d|format!("{}:{}",d.id_vendor,d.id_product))).collect();let mut salt=[0;32];for(i,v)in salt.iter_mut().enumerate(){*v=i as u8;}
    report::Input{dmi,pci,usb,acpi,edid,kernel_flavour:"hwe".into(),raw_dmi:raw.clone(),host:redact::Context{raw_dmi:raw,allowed_identifiers:allowed,hostname:"mohit-thinkpad".into(),user:"mohit".into(),logname:"mohit".into(),machine_ids:vec!["4d7e2a1b9c8f0e3d5a6b7c8d9e0f1a2b".into()],raw_serials:vec![]},salt:redact::Salt(salt)}
}

#[test]
fn report_formats_redact_fixture_json_and_profile_yaml() {
    let input=report_input();
    for format in [report::Format::Text,report::Format::Json,report::Format::Profile] {for deep in [false,true] {
        let bytes=report::render(&input,report::Options{format,deep}).unwrap();let text=String::from_utf8(bytes.clone()).unwrap();
        for secret in ["N0ABCDE12345","BOARDSERIAL9","CHASSISSERIAL7","ASSET-TAG-778899","BOARD-ASSET-1122","4C4C4544-0051-3810-8043-B9C04F503632","mohit-thinkpad","4d7e2a1b9c8f0e3d5a6b7c8d9e0f1a2b"] {assert!(!text.contains(secret),"{format:?}: {secret}");}
        if format==report::Format::Json {let value:serde_json::Value=serde_json::from_slice(&bytes).unwrap();assert_eq!(value["machine"]["sys_vendor"],"ASUSTeK COMPUTER INC.");assert_eq!(value["notes"]["serials_are_tokens"],true);if deep{assert!(value["platform"]["acpi_tables"].is_array());}}
        if format==report::Format::Profile {assert!(text.contains("product_version: \"1.0\""));assert!(text.contains("kernel: hwe\n"));assert!(!text.contains("sha256:"));}
    }}
    assert_eq!(report::yaml_string("1.0"),"\"1.0\"");assert_eq!(report::yaml_string("true"),"\"true\"");assert_eq!(report::slug("ASUSTeK COMPUTER INC.-ROG G16"),"asustek-computer-inc-rog-g16");assert!(report::is_placeholder("To Be Filled By O.E.M."));
    let mut leaking=report_input();leaking.host.raw_serials.push("DO-NOT-EMIT".into());leaking.dmi.board_name="DO-NOT-EMIT".into();assert!(report::render(&leaking,report::Options::default()).unwrap_err().contains("report refused"));
    assert!(report::raw_path_refuses_under_ci("1"));assert!(!report::raw_path_refuses_under_ci(""));
}

#[test]
fn every_quirk_machine_fixture_has_expected_layers() {
    let hw=hardware();let defs=quirks::load_quirks(hw.join("models"),hw.join("components")).unwrap();let root=hw.join("testdata/machines");
    for e in fs::read_dir(root).unwrap().filter_map(Result::ok).filter(|e|e.file_type().map(|t|t.is_dir()).unwrap_or(false)) {let path=e.path();let expected:Vec<String>=serde_json::from_slice(&fs::read(path.join("expected_layers.json")).unwrap()).unwrap();let got=quirks::match_machine(&defs,&fs_at(&path)).unwrap().into_iter().map(|m|m.def.id).collect::<Vec<_>>();assert_eq!(got,expected,"{}",path.display());}
}
