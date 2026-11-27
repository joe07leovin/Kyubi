# Plant screens for owner review

Start with the transfer line in A, then look at the same line in B. Before reading the numbers, which machine needs attention? In C, trace the return line and find which instrument controls the inlet valve.

| View | [A · Normal transfer](transfer.html) | [B · Stale flow and high tank level](transfer-fault.html) | [C · Wash-water recovery](wash-recovery.html) |
|---|---|---|---|
| Desktop · light | [![Normal transfer, 1366x768, light](transfer.review-1366x768-light.png)](transfer.review-1366x768-light.png) | [![Transfer fault, 1366x768, light](transfer-fault.review-1366x768-light.png)](transfer-fault.review-1366x768-light.png) | [![Wash-water recovery, 1366x768, light](wash-recovery.review-1366x768-light.png)](wash-recovery.review-1366x768-light.png) |
| Desktop · night | [![Normal transfer, 1366x768, night](transfer.review-1366x768-night.png)](transfer.review-1366x768-night.png) | [![Transfer fault, 1366x768, night](transfer-fault.review-1366x768-night.png)](transfer-fault.review-1366x768-night.png) | [![Wash-water recovery, 1366x768, night](wash-recovery.review-1366x768-night.png)](wash-recovery.review-1366x768-night.png) |
| Phone · light | [![Normal transfer, 390x844, light](transfer.review-390x844-light.png)](transfer.review-390x844-light.png) | [![Transfer fault, 390x844, light](transfer-fault.review-390x844-light.png)](transfer-fault.review-390x844-light.png) | [![Wash-water recovery, 390x844, light](wash-recovery.review-390x844-light.png)](wash-recovery.review-390x844-light.png) |
| Phone · night | [![Normal transfer, 390x844, night](transfer.review-390x844-night.png)](transfer.review-390x844-night.png) | [![Transfer fault, 390x844, night](transfer-fault.review-390x844-night.png)](transfer-fault.review-390x844-night.png) | [![Wash-water recovery, 390x844, night](wash-recovery.review-390x844-night.png)](wash-recovery.review-390x844-night.png) |

Open any image at full size. The mini captured the pages at desktop width (1366 CSS pixels) and phone width (390 CSS pixels), at 2× resolution. On phones the two areas of C stack in process order.

**Reduced-size review.** At one quarter of the desktop viewport width, the four machines still read left to right in A and B. The extra alarm line distinguishes B, but identifying the tank and the stale pump reading still takes a closer look. In C the return loop is visible at this size; the dashed level-control signal needs the full-size image to trace reliably. The next check is whether a plant operator can locate and explain the fault in five seconds. That timing has not been measured.
