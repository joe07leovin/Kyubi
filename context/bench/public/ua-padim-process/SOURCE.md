# OPC Foundation PADIM process-reading variables

Answer key: **DRAFT — OT review required**, not validated ground truth.
Source: [OPCFoundation/UA-Nodeset PADIM](https://github.com/OPCFoundation/UA-Nodeset/blob/2cfb50aba4e0fad4adfaebe987876406abf2bd3a/PADIM/Opc.Ua.PADIM.NodeSet2.xml).
Revision: `2cfb50aba4e0fad4adfaebe987876406abf2bd3a` (the same revision as ua-di).
Source XML SHA-256: `2225bc3b7829b01cb72925d519fd49c4d6315231464715e7b509fb7ca4e6e40b`.
Licence: [MIT](https://github.com/OPCFoundation/UA-Nodeset/blob/2cfb50aba4e0fad4adfaebe987876406abf2bd3a/LICENSE.md),
verified at the pinned primary repository; unmodified notice retained in LICENSE.
These are process-device model variable declarations, not a live plant capture.
Selection: top-level UAVariable nodes whose BrowseName ends in Temperature, Pressure,
VolumeFlow, MassFlow, Voltage, Current, Power or Density; sorted by NodeId, first 300.
70 tags and 70 DRAFT quantity cells. Original NodeId retained;
BrowseName namespace prefix removed, original ParentNodeId ancestry plus the resource name projected to the full path.
No numeric values or inferred engineering units retained. Configuration siblings such as
LowFlowCutOff are excluded. Source process quantities include sample-cell, reactor,
catalyst and internal temperatures, sample/carrier-gas pressure and volume flow.
DRAFT adjudication: those explicit physical-quantity suffixes mean thermal quantity,
pressure, throughput, voltage, current, power or density respectively. No machine, place
or unit answer is invented. Answers use independent world IDs, not dictionary output.
