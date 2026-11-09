import type { Policy } from "../types";
import { Message, PageTitle } from "../components";
import Evidence from "./Evidence";
export default function Business({ policy }: { policy: Policy }) {
  return (
    <>
      <PageTitle
        eyebrow="BUSINESS · F4"
        title="Business resources"
        description="Original business observations retain their source, resource kind and status. A past observation is not a current vendor state."
      />
      <Message summary="Business actions are not enabled">
        Read-only evidence in this copy. Native business setup, complete
        resource projections and governed action input are not enabled yet. No
        vendor mutation can be sent from this page.
      </Message>
      <Evidence policy={policy} business />
    </>
  );
}
