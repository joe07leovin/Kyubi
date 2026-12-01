# Lanes

One file per lane (`<lane>.md`), its current task on top. Finished task files are deleted
once merged (git history keeps them). The open work for every lane comes from the holes list
(`tasks/known-holes.md`); a lane file names which holes it owns.

Your prompt is: `Read tasks/lanes/README.md and tasks/lanes/<your lane>.md and do the task on top.`

Rules on top of rules.md:
- Work only on your lane's one branch; never push to another lane's branch.
- Before COMPLETE: the guard tests and the tests of every crate you touched (tools/affected.py)
  pass on the mini; paste the proof. A COMPLETE without it is sent back.
- Decide within the design; ask only for an owner decision or a contradiction.
