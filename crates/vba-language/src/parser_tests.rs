//! Parser tests: fixture-driven coverage of the approved grammar subset and
//! error-recovery behavior.

use crate::lexer::lex;
use crate::parser::{DiagnosticSeverity, ModuleMember, SymbolKind, parse};

#[test]
fn parses_sub_and_function_procedures_with_symbols() {
    let tokens = lex(
        "Sub DoThing(ByVal count As Long)\r\n  count = count + 1\r\nEnd Sub\r\nFunction Name() As String\r\nEnd Function\r\n",
    );
    let module = parse(&tokens);
    let procedures: Vec<_> = module
        .members
        .iter()
        .filter_map(|member| match member {
            ModuleMember::Procedure {
                name, is_function, ..
            } => Some((name, is_function)),
            _ => None,
        })
        .collect();
    assert_eq!(
        procedures,
        vec![
            (&"DoThing".to_string(), &false),
            (&"Name".to_string(), &true),
        ]
    );
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.name == "DoThing" && symbol.kind == SymbolKind::Procedure)
    );
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.name == "count" && symbol.kind == SymbolKind::Parameter)
    );
}

#[test]
fn parses_property_accessors() {
    let tokens = lex(
        "Property Get Caption() As String\r\nEnd Property\r\nProperty Let Caption(v As String)\r\nEnd Property\r\n",
    );
    let module = parse(&tokens);
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Property { name, property_kind, .. } if name == "Caption"
    )));
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.kind == SymbolKind::PropertyGet)
    );
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.kind == SymbolKind::PropertyLet)
    );
}

#[test]
fn parses_type_definitions_and_enums() {
    let tokens = lex(
        "Type Point\r\n  x As Long\r\n  y As Long\r\nEnd Type\r\nEnum Color\r\n  Red\r\n  Green\r\nEnd Enum\r\n",
    );
    let module = parse(&tokens);
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::TypeDefinition { name, members: 2 } if name == "Point"
    )));
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Enumeration { name, members } if name == "Color" && members.len() == 2
    )));
    assert!(
        module
            .symbols
            .iter()
            .any(|symbol| symbol.kind == SymbolKind::EnumMember && symbol.name == "Red")
    );
}

#[test]
fn unterminated_procedure_produces_error_and_terminates() {
    let tokens = lex("Sub Broken\r\n  x = 1\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VBA0010"),
        "{:?}",
        module.diagnostics
    );
    // The member is still recorded (recovery keeps the discovered symbol).
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Procedure { name, .. } if name == "Broken"
    )));
}

#[test]
fn unexpected_tokens_recover_at_statement_boundaries() {
    let tokens = lex("Sub Ok\r\nEnd Sub\r\n@@@@\nSub Ok2\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "VBA0002" || diagnostic.code == "VBA0001"),
        "unexpected tokens must be reported: {:?}",
        module.diagnostics
    );
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Procedure { name, .. } if name == "Ok2"
    )));
}

#[test]
fn deep_nesting_is_bounded_and_terminates() {
    let mut source = String::new();
    for _ in 0..40 {
        source.push_str("If x Then\r\n");
    }
    for _ in 0..40 {
        source.push_str("End If\r\n");
    }
    source.push_str("Sub Main\r\nEnd Sub\r\n");
    let tokens = lex(&source);
    let module = parse(&tokens);
    // The parse terminates and Main is discovered.
    assert!(module.members.iter().any(|member| matches!(
        member,
        ModuleMember::Procedure { name, .. } if name == "Main"
    )));
}

#[test]
fn empty_and_whitespace_source_parse_cleanly() {
    let module = parse(&lex("\r\n\r\n' only a comment\r\n"));
    assert!(module.diagnostics.is_empty());
}

#[test]
fn diagnostics_are_bounded() {
    let mut source = String::new();
    for _ in 0..500 {
        source.push_str("@@@\n");
    }
    let module = parse(&lex(&source));
    assert!(module.diagnostics.len() <= 200);
}

#[test]
fn option_and_attribute_statements_recorded() {
    let tokens = lex("Option Explicit\r\nAttribute VB_Name = \"m\"\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .options
            .iter()
            .any(|option| option.contains("Explicit"))
    );
    assert!(
        module
            .attributes
            .iter()
            .any(|attribute| attribute.contains("VB_Name"))
    );
}

#[test]
fn unsupported_constructs_are_not_semantic_errors() {
    // A Declare statement is recorded as an unsupported-mode member with an
    // informational diagnostic only if the grammar cannot model it.
    let tokens = lex("Declare PtrSafe Function Beep Lib \"winmm\" (ByVal t As Long) As Long\r\n");
    let module = parse(&tokens);
    assert!(
        module
            .members
            .iter()
            .any(|member| matches!(member, ModuleMember::Declare { .. }))
    );
    // No confirmed semantic error is claimed for the declare statement itself.
    assert!(
        !module
            .diagnostics
            .iter()
            .any(
                |diagnostic| diagnostic.severity == DiagnosticSeverity::Error
                    && diagnostic.message.contains("Declare")
            )
    );
}

#[test]
fn locals_inside_procedure_bodies_are_collected_with_container() {
    let tokens = lex("Sub Main()\r\nDim count As Long\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    assert!(module.symbols.iter().any(|symbol| symbol.name == "count"
        && symbol.kind == SymbolKind::Variable
        && symbol.container.as_deref() == Some("Main")));
}

#[test]
fn ast_is_serializable() {
    let tokens = lex("Sub Main()\r\nEnd Sub\r\n");
    let module = parse(&tokens);
    let json = serde_json::to_string(&module).unwrap();
    let round: crate::parser::Module = serde_json::from_str(&json).unwrap();
    assert_eq!(round.members.len(), module.members.len());
}
