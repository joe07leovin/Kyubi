# UX-03: never send old values back

Branch `main-work/ux-honest-states` (after UX-02). Peer review: a connection's settings form sent
every field that differed from the draft, so a field someone else changed meanwhile was
overwritten with the old value this person still had on screen.

## Implemented

`ConnectionStep` remembers what each field held when the person began (their base):
- only fields they changed are sent;
- a field they did not touch follows the draft as it changes;
- a field the draft changed under their edit is a conflict, shown as "When you began / Now in the
  draft / Yours" with Take theirs or Keep mine; Save and Test wait until each is chosen;
- once the draft holds what they typed (their save went in), that is their new base.

Regression: ConnectionStep test (another person changes the address and the port while this one
edits the address: the port follows and is not sent, the address is a conflict, Keep mine sends
only the address).

## Served / visually checked

Screen-level test only; the conflict card uses the existing warning tint and facts list.
