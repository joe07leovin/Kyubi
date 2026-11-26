//! The PLC reader on public exports (testdata/documents/plc/SOURCES.md) and hostile input.
//! Inline snippets use EXAMPLE names only.
#![allow(clippy::unwrap_used)]
use super::*;
use std::path::Path;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/documents/plc")
            .join(name),
    )
    .unwrap()
}

fn settings() -> Settings {
    Settings::shipped().unwrap()
}

fn findings(name: &str) -> Vec<Finding> {
    read(name, &fixture(name), &settings()).unwrap()
}

fn has(found: &[Finding], kind: &str, subject: &str, value: &str, line: u32) -> bool {
    found
        .iter()
        .any(|f| f.kind == kind && f.subject == subject && f.value == value && f.page == line)
}

fn text(name: &str, source: &str) -> Vec<Finding> {
    read(name, source.as_bytes(), &settings()).unwrap()
}

#[test]
fn plcopen_symbols_machines_constants_and_networks_with_their_lines() {
    let f = findings("beremiz-first-steps.plc.xml");
    assert!(f.iter().all(|f| f.how == "plc:plcopen-tc6"));
    assert!(has(&f, "tag", "Cnt1", "INT", 26));
    assert!(has(
        &f,
        "tag",
        "InputsNumber",
        "REAL — Количество входных значений",
        53
    ));
    // An instance of the export's own function block is a machine of that kind.
    assert!(has(&f, "machine", "CounterST0", "CounterST", 116));
    assert!(has(&f, "constant", "ResetCounterValue", "= 17", 1216));
    // FBD: the output depends on its inputs through the blocks between.
    assert!(has(
        &f,
        "relationship",
        "Cnt1",
        "depends on Reset (through CounterST)",
        374
    ));
    assert!(has(
        &f,
        "relationship",
        "OUT",
        "depends on ResetCounterValue, Reset (through SEL, ADD)",
        577
    ));
    assert!(f.iter().all(|f| f.place.contains("line ")));
}

#[test]
fn ladder_coils_are_set_and_reset_by_their_contacts_and_standard_blocks_are_not_machines() {
    let f = findings("beremiz-traffic-light.plc.xml");
    assert!(has(
        &f,
        "relationship",
        "ORANGE_LIGHT",
        "set by NOT ORANGE_LIGHT (through R_TRIG, TON)",
        246
    ));
    assert!(has(
        &f,
        "relationship",
        "STOP",
        "depends on SWITCH_BUTTON (through NOT)",
        384
    ));
    assert!(has(
        &f,
        "machine",
        "trafic_light_sequence0",
        "traffic_light_sequence",
        1217
    ));
    assert!(!f.iter().any(|f| f.kind == "machine" && f.value == "TON"));
}

#[test]
fn hmi_state_animations_confirm_what_values_mean() {
    let hmi = findings("beremiz-traffic-light.svghmi.svg");
    assert!(has(
        &hmi,
        "meaning",
        "REDLIGHT",
        "HMI Switch states: false, true",
        1309
    ));
    assert!(has(
        &hmi,
        "hmi",
        "SWITCHBUTTON",
        "shown by an HMI ToggleButton",
        1424
    ));
    let mut program = findings("beremiz-traffic-light.plc.xml");
    let confirmed = confirmed_by_hmi(&mut program, &hmi);
    for name in [
        "RedLight",
        "OrangeLight",
        "GreenLight",
        "PedestrianRedLight",
    ] {
        assert!(confirmed.iter().any(|c| c == name), "{confirmed:?}");
    }
    assert!(
        !confirmed.iter().any(|c| c == "SwitchButton"),
        "a button has no states"
    );
}

#[test]
fn twincat_enumerations_constants_limits_and_instances() {
    let dut = findings("tcunit-E_AssertionType.TcDUT");
    assert!(has(
        &dut,
        "meaning",
        "E_AssertionType",
        "0 = Type_UNDEFINED",
        8
    ));
    assert!(has(&dut, "meaning", "E_AssertionType", "2 = Type_BOOL", 12));
    let gvl = findings("tcunit-GVL_Param_TcUnit.TcGVL");
    assert!(has(&gvl, "constant", "MaxNumberOfTestSuites", "= 1000", 6));
    assert!(has(&gvl, "limit", "MaxNumberOfTestSuites", "= 1000", 6));
    assert!(has(
        &gvl,
        "constant",
        "TimeBetweenTestSuitesExecution",
        "= T#0MS",
        46
    ));
    let pou = findings("tcunit-FB_TestSuite.TcPOU");
    assert!(has(
        &pou,
        "machine",
        "AssertResults",
        "FB_AssertResultStatic",
        32
    ));
    assert!(pou.iter().any(|f| f.place.starts_with("AddTest, line ")));
}

#[test]
fn structured_text_case_meanings_units_limits_and_interlocks() {
    let f = text(
        "example.st",
        "PROGRAM EXAMPLE_Main
VAR
    Pump_101 : FB_Pump;          (* EXAMPLE pump *)
    Level AT %IW10 : REAL;       (* tank level [m] *)
    Temp_HiHi : REAL := 95.0;    // trip temperature in degC
    State : INT;
    Run, Fault : BOOL;
END_VAR
CASE State OF
    0: (* stopped *)
        Run := FALSE;
    1: // running
        Run := TRUE;
    2: (* fault *)
        Fault := TRUE;
END_CASE;
IF Level > 80.0 THEN
    Run := FALSE;
END_IF;
Pump_101.Start := Run AND NOT Fault;
END_PROGRAM",
    );
    assert!(f.iter().all(|f| f.how == "plc:structured-text"));
    assert!(has(&f, "machine", "Pump_101", "FB_Pump", 3));
    assert!(has(&f, "tag", "Level", "REAL at %IW10 — tank level [m]", 4));
    assert!(has(&f, "unit", "Level", "m", 4));
    assert!(has(&f, "unit", "Temp_HiHi", "degC", 5));
    assert!(has(&f, "limit", "Temp_HiHi", "= 95.0", 5));
    assert!(has(&f, "tag", "Fault", "BOOL", 7));
    assert!(has(&f, "meaning", "State", "0 = stopped", 10));
    assert!(has(&f, "meaning", "State", "1 = running", 12));
    assert!(has(&f, "meaning", "State", "2 = fault", 14));
    assert!(has(&f, "limit", "Level", "> 80.0", 17));
    assert!(has(&f, "relationship", "Run", "set FALSE when Level", 18));
    assert!(has(
        &f,
        "relationship",
        "Pump_101.Start",
        "depends on Run, NOT Fault",
        20
    ));
}

#[test]
fn l5x_and_tia_profiles_read_tags_rungs_and_members() {
    let l5x = text(
        "example.L5X",
        r#"<?xml version="1.0" encoding="UTF-8"?>
<RSLogix5000Content SchemaRevision="1.0">
<Controller Name="EXAMPLE">
<AddOnInstructionDefinitions><AddOnInstructionDefinition Name="AOI_Valve"/></AddOnInstructionDefinitions>
<Tags>
<Tag Name="Valve_7" DataType="AOI_Valve"><Description>EXAMPLE valve</Description></Tag>
<Tag Name="Start" DataType="BOOL"/>
</Tags>
<Programs><Program Name="EXAMPLE_Prog"><Routines>
<Routine Name="Main" Type="RLL"><RLLContent><Rung Number="0"><Text>XIC(Start)XIO(Stop)OTE(Motor);</Text></Rung></RLLContent></Routine>
<Routine Name="Calc" Type="ST"><STContent>
<Line Number="0">IF Level &gt; 2.5 THEN</Line>
<Line Number="1">Alarm := TRUE;</Line>
<Line Number="2">END_IF;</Line>
</STContent></Routine>
</Routines></Program></Programs>
</Controller>
</RSLogix5000Content>"#,
    );
    assert!(l5x.iter().all(|f| f.how == "plc:rockwell-l5x"));
    assert!(has(&l5x, "machine", "Valve_7", "AOI_Valve", 6));
    assert!(has(&l5x, "tag", "Valve_7", "AOI_Valve — EXAMPLE valve", 6));
    assert!(has(
        &l5x,
        "relationship",
        "Motor",
        "OTE depends on Start, NOT Stop",
        10
    ));
    assert!(has(&l5x, "limit", "Level", "> 2.5", 12));
    assert!(has(
        &l5x,
        "relationship",
        "Alarm",
        "set TRUE when Level",
        13
    ));
    let tia = text(
        "example.xml",
        r#"<?xml version="1.0" encoding="utf-8"?>
<Document>
<SW.Blocks.FB ID="0"><AttributeList><Interface><Sections><Section Name="Static">
<Member Name="Motor_3" Datatype="&quot;FB_Motor&quot;"><Comment><MultiLanguageText Lang="en-US">EXAMPLE motor</MultiLanguageText></Comment></Member>
<Member Name="Speed_SP" Datatype="Real"/>
</Section></Sections></Interface></AttributeList></SW.Blocks.FB>
</Document>"#,
    );
    assert!(tia.iter().all(|f| f.how == "plc:tia-openness"));
    assert!(has(&tia, "machine", "Motor_3", "FB_Motor", 4));
    assert!(has(
        &tia,
        "tag",
        "Motor_3",
        "\"FB_Motor\" — EXAMPLE motor",
        4
    ));
    assert!(has(&tia, "tag", "Speed_SP", "Real", 5));
}

#[test]
fn hostile_programs_are_refused_with_a_reason_never_a_crash() {
    let s = settings();
    let refused = |name: &str, bytes: &[u8]| read(name, bytes, &s).unwrap_err().0;
    let mut small = s.clone();
    small.document_bytes = 10;
    assert!(read("x.st", b"VAR A : INT; END_VAR", &small).is_err());
    assert!(refused("x.st", b"\xff\xfe").contains("UTF-8"));
    assert!(refused("x.xml", b"<project><pou>").contains("not a readable"));
    // Entities and DTDs are never expanded.
    let laughs = br#"<?xml version="1.0"?><!DOCTYPE p [<!ENTITY a "aaaa">]><project>&a;</project>"#;
    assert!(read("x.xml", laughs, &s).is_err());
    // Nesting beyond xml_depth.
    let deep = format!("{}{}", "<project>", "<pou>".repeat(s.xml_depth + 1));
    assert!(read("x.xml", deep.as_bytes(), &s).is_err());
    // More findings than allowed.
    let mut few = s.clone();
    few.findings = 2;
    let many = "VAR\nA : INT;\nB : INT;\nC : INT;\nEND_VAR";
    assert!(
        read("x.st", many.as_bytes(), &few)
            .unwrap_err()
            .0
            .contains("findings")
    );
    // More lines than allowed.
    let mut short = s.clone();
    short.lines = 2;
    assert!(
        read("x.st", b"A;\nB;\nC;", &short)
            .unwrap_err()
            .0
            .contains("lines")
    );
    // Unterminated comments and strings, a cycle in a network, odd bytes: read, never a crash.
    for source in [
        "(* never closed\nVAR A : INT; END_VAR",
        "VAR A : STRING := 'never closed; END_VAR",
        "CASE OF 1: END_CASE; IF THEN := ;; END_IF END_IF",
        ":= := : ; ( ) [ ] .. % AT",
        "TYPE E : ( A := 99999999999999999999999, B ); END_TYPE",
    ] {
        assert!(read("x.st", source.as_bytes(), &s).is_ok(), "{source}");
    }
    let cycle = r#"<project><pou name="P"><body><LD>
<contact localId="1"><connectionPointIn><connection refLocalId="2"/></connectionPointIn><variable>A</variable></contact>
<contact localId="2"><connectionPointIn><connection refLocalId="1"/></connectionPointIn><variable>B</variable></contact>
<coil localId="3"><connectionPointIn><connection refLocalId="2"/></connectionPointIn><variable>C</variable></coil>
</LD></body></pou></project>"#;
    let f = read("x.xml", cycle.as_bytes(), &s).unwrap();
    assert!(
        f.iter()
            .any(|f| f.subject == "C" && f.value == "depends on B, A")
    );
    // A name that is not a program: no profile, said plainly.
    assert!(refused("x.bin", b"\x00\x01").contains("profile"));
    assert!(refused("", b"VAR\x00").contains("profile"));
}

#[test]
fn the_shipped_profiles_are_valid_and_a_profile_without_xml_or_text_is_refused() {
    let p = Profiles::shipped().unwrap();
    for name in [
        "plcopen-tc6",
        "twincat",
        "rockwell-l5x",
        "tia-openness",
        "structured-text",
        "svghmi",
    ] {
        assert!(p.profile.iter().any(|x| x.name == name), "{name}");
    }
    let bad = SHIPPED.replace("root = \"svg\"", "");
    assert!(Profiles::parse(&bad).is_err());
}

#[test]
fn tia_plc_tag_tables_and_scl_sources() {
    let tags = text(
        "Tags.xml",
        r#"<?xml version="1.0" encoding="utf-8"?>
<Document>
<SW.Tags.PlcTagTable ID="0"><ObjectList>
<SW.Tags.PlcTag ID="1"><AttributeList>
<DataTypeName>Bool</DataTypeName>
<LogicalAddress>%I0.0</LogicalAddress>
<Name>EXAMPLE_Start</Name>
</AttributeList></SW.Tags.PlcTag>
</ObjectList></SW.Tags.PlcTagTable>
</Document>"#,
    );
    assert!(has(&tags, "tag", "EXAMPLE_Start", "Bool at %I0.0", 4));
    let scl = text(
        "Pump.scl",
        "FUNCTION_BLOCK \"FB_ExamplePump\"
VAR_INPUT
    Start : Bool; // start request
    Pressure : Real; // discharge pressure in bar
END_VAR
BEGIN
    IF #Pressure > 6.5 THEN
        #Trip := TRUE;
    END_IF;
END_FUNCTION_BLOCK",
    );
    assert!(scl.iter().all(|f| f.how == "plc:structured-text"));
    assert!(has(
        &scl,
        "tag",
        "Pressure",
        "Real — discharge pressure in bar",
        4
    ));
    assert!(has(&scl, "unit", "Pressure", "bar", 4));
}

#[test]
fn schneider_mitsubishi_and_omron_profiles() {
    let xef = text(
        "station.xef",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<FEFExchangeFile>
<FBSource nameOfFBType="FB_ExampleValve"/>
<dataBlock>
<variables name="Valve_12" typeName="FB_ExampleValve"><comment>EXAMPLE valve</comment></variables>
<variables name="Flow" typeName="REAL" topologicalAddress="%MW100"><comment>flow [m3/h]</comment></variables>
</dataBlock>
<program><identProgram name="Main" type="section" task="MAST"></identProgram>
<STSource>IF Flow &gt; 120.0 THEN
    Alarm := TRUE;
END_IF;</STSource>
</program>
</FEFExchangeFile>"#,
    );
    assert!(xef.iter().all(|f| f.how == "plc:schneider-control-expert"));
    assert!(has(&xef, "machine", "Valve_12", "FB_ExampleValve", 5));
    assert!(has(&xef, "tag", "Flow", "REAL at %MW100 — flow [m3/h]", 6));
    assert!(has(&xef, "unit", "Flow", "m3/h", 6));
    assert!(has(&xef, "limit", "Flow", "> 120.0", 9));
    let gx = text(
        "labels.csv",
        "Label Name,Data Type,Class,Assign (Device/Label),Initial Value,Constant,Comment
EXAMPLE_Run,Bit,VAR_GLOBAL,M100,,,\"run, latched\"
EXAMPLE_Speed_SP,Word [Signed],VAR_GLOBAL,D200,1500,,speed setpoint rpm",
    );
    assert!(gx.iter().all(|f| f.how == "plc:mitsubishi-gxworks"));
    assert!(has(
        &gx,
        "tag",
        "EXAMPLE_Run",
        "Bit at M100 — run, latched",
        2
    ));
    assert!(has(&gx, "limit", "EXAMPLE_Speed_SP", "= 1500", 3));
    assert!(has(&gx, "unit", "EXAMPLE_Speed_SP", "rpm", 3));
    let comments = text(
        "comments.csv",
        "Device Name\tComment\nX0\tEXAMPLE start button\n",
    );
    assert!(has(
        &comments,
        "tag",
        "X0",
        "at X0 — EXAMPLE start button",
        2
    ));
    let sysmac = text(
        "variables.txt",
        "Name\tData Type\tInitial Value\tAT\tRetain\tConstant\tNetwork Publish\tComment
EXAMPLE_Level\tREAL\t\t\tFALSE\tFALSE\tDo not publish\ttank level in mm
EXAMPLE_Mixer\tFB_Mixer\t\t\tFALSE\tFALSE\tDo not publish\t",
    );
    assert!(sysmac.iter().all(|f| f.how == "plc:omron-sysmac"));
    assert!(has(
        &sysmac,
        "tag",
        "EXAMPLE_Level",
        "REAL — tank level in mm",
        2
    ));
    assert!(has(&sysmac, "unit", "EXAMPLE_Level", "mm", 2));
    assert!(has(&sysmac, "machine", "EXAMPLE_Mixer", "FB_Mixer", 3));
    // A logbook is not a symbol table.
    assert!(!is_program(
        "shift log.csv",
        b"time,event\n2026-11-24,EXAMPLE tripped"
    ));
    assert!(is_program("labels.csv", gx_header().as_bytes()));
}

fn gx_header() -> &'static str {
    "Label Name,Data Type,Comment\nA,Bit,x"
}
