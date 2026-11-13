# PLCopen source names

Read-only reader for PLCopen TC6 2.01 XML (the IEC 61131-10 exchange family).
Layout: [PLCopen XML exchange](https://www.plcopen.org/standards/xml-echange/)
and the [official TC6 2.01 schema publication](https://www.plcopen.org/download_file/force/5087ac70-cfa8-4ff6-ae33-ae67a71fd0b2/342/).

Extracts assigned variable addresses, names, declared types, documentation and
containing program/configuration/resource names. Variables without an address
are reported as omissions; Kyubi never allocates addresses. Other XML remains
in exact-file evidence. This is bounded extraction, not complete XSD validation;
foreign extension content is not interpreted. Only UTF-8 TC6_0201 is admitted.
No unit, scaling or sort is invented from a name or type.

`sample.xml` and `vanished.xml` are tiny synthetic fixtures written for Kyubi
from that published layout, not copied vendor projects. The shared names suite
runs the installed executable through Browse and checks source changes,
disagreements, missing declarations and refusals.

Follow [the file intake guide](../../docs/tutorials/021-names-from-files.md).

Element selectors, scope addressing and version checks live in `profile.toml`;
the shared XML mechanism contains no layout or vendor names.
