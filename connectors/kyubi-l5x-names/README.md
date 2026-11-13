# Logix export source names

Read-only reader for L5X SchemaRevision 1.0.
Layout: Rockwell Automation's [Logix 5000 Controllers Import/Export Reference,
1756-RM014](https://literature.rockwellautomation.com/idc/groups/literature/documents/rm/1756-rm014_-en-p.pdf),
chapter 6: Tag, Description, DataType, EngineeringUnits/EngineeringUnit and
program-scoped tags.

Controller tags use their declared name as address; program tags use
`Program:<program>.<tag>`. Extracts whole-tag descriptions, types, whole-tag
engineering units and the containing program. Member-specific comments/units,
UDT members, array elements, aliases and instructions are not flattened or
executed. Unknown content stays in exact-file evidence. An absent attribute
stays absent; no sort or scaling is guessed. UTF-8 XML only, no DTD or entities
other than built-in/numeric character references.

`sample.xml` and `vanished.xml` were written for Kyubi from the public layout;
no vendor project or sample was copied. Both pass the unchanged shared names
suite through the installed Browse transport.

Follow [the file intake guide](../../docs/tutorials/021-names-from-files.md).

Element selectors, scope addressing and version checks live in `profile.toml`;
the shared XML mechanism contains no layout or vendor names.
