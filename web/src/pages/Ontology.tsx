import type { Policy } from "../types";
import { Message, PageTitle } from "../components";
import Reference from "./Reference";
export default function Ontology({ policy }: { policy: Policy }) {
  return (
    <>
      <PageTitle
        eyebrow="ONTOLOGY · F6"
        title="Meaning and relationships"
        description="Inspect configured definitions, classes and rules. Original observations and reviewed interpretations remain separate."
      />
      <Message>
        Current reference view. Relationship review, known-issue editing and
        document attachment are not implemented yet. Similar names do not
        automatically create a relationship.
      </Message>
      <Reference kind="ontology" policy={policy} />
    </>
  );
}
