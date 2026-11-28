# First live rule on the synthetic site

## Result

Ask drafted rule `counter-high` version 1 from a sentence on the isolated mini site `synthetic-rule-proof`. A second identity approved it after a test on recorded readings passed. The running collector then sealed a true result. The native PostgreSQL destination and the live Rules screen agreed on its firing time, **1795887419871 ms UTC**.

![Approved rule firing on the synthetic site, with the count condition met](first-live-rule-proof/firing.png)

| Step | Observed evidence |
| --- | --- |
| Ask | The proof used a loopback llama.cpp server (b12835) and the publisher's Qwen2.5-Coder-3B-Instruct Q4_K_M model. Kyubi checked and kept the draft. The screenshot shows the original sentence, the reviewed scope and condition, and the separate author and approver. |
| Recorded test | Before approval, the Rules API returned the recorded counter readings 125, 126 and 127. The version test replayed them and first fired at 1795887069796 ms UTC. The draft's separate multi-day preview had no result. [Pre-approval screen data and recorded test](first-live-rule-proof/verified-before-approval.json) |
| Approval | `admin.Proof_reviewer` kept the draft. The separate `synthetic-reviewer` identity reviewed its version digest and approved version 1. |
| SQL delivery | The rules-capable native PostgreSQL adapter delivered the sealed rule result to `proof_rules.public.kyubi_evidence` at position 24720. The verification decoded the rule ID, instance, definition hash, event time and true result from the stored envelope. [PostgreSQL receipt](first-live-rule-proof/sql-firing-receipt.json) |
| Screen | A browser session loaded the actual Rules page. Its rule-detail response gave the same rule ID and firing time. The rendered detail showed “firing”, the count condition marked “met”, and the approval identity. |

The approved scope applies to each equipment instance with a matching count reading. Only one mapped instance qualified on this proof site. The generated rule ID and input name differ from the names suggested in the sentence. Review the actual scope and condition before approving a version at another site.

## Runtime repair

On the proof site, Ask could bind an equipment row by its projected hierarchy level when its projected kind was empty. The evaluator originally chose the kind field when loading the schema and missed that row. The recorded test failed before approval. The evaluator now resolves each row using the same fallback order as Ask. The same saved readings passed on the repaired engine. The regression is `runtime::model::tests::a_row_without_a_kind_binds_by_its_projected_level`.

## Owner's plant run

The owner needs a confirmed source point, its equipment, measure, sort and unit, retained readings spanning the intended condition, a configured Ask provider, an independent reviewer, and a destination package that advertises rules-log delivery. Test the generated version on the site's recorded values and inspect which equipment it selects. After approval, compare the first live Rules firing time with the decoded SQL result for that rule and instance. The plant run and the separate 250 ms performance target remain open.
