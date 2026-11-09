import type { Policy } from "../types";
import { Message, PageTitle } from "../components";
import Reference from "./Reference";
export default function Model({ policy }: { policy: Policy }) {
  return (
    <>
      <PageTitle
        eyebrow="MODEL · F5"
        title="Context model"
        description="Explore the currently configured entities, source mappings and schema context. Model instances remain distinct from ontology definitions."
      />
      <Message summary="Schema editing is not available yet">
        Current reference view. Importing, reviewing and activating a
        company-owned schema is not implemented in this copy; no new standard is
        selected here.
      </Message>
      <Reference kind="model" policy={policy} />
    </>
  );
}
