import type { Policy } from "../types";
import { PageTitle } from "../components";
import Evidence from "./Evidence";
export default function Inspect({ policy }: { policy: Policy }) {
  return (
    <>
      <PageTitle
        eyebrow="INSPECT · F3"
        title="Original evidence"
        description="Read sealed observations, gaps, mapping changes and command history without changing the source records."
      />
      <Evidence policy={policy} />
    </>
  );
}
