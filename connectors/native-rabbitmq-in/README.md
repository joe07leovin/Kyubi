# RabbitMQ consume in

Reads messages from existing RabbitMQ queues over AMQP 0-9-1 (plaintext, SASL PLAIN or
ANONYMOUS, RabbitMQ 3.8.0 or newer). One channel is one queue.

**May repeat after a crash, never skips.** A delivery is acknowledged to the broker only
when the host sends the matching sealed-through receipt, that is after the previous read's messages were
handed over. Whatever is unacknowledged when the package, the connection or the host
stops goes back to the queue and is delivered again, marked with status `1`
(redelivered). The broker keeps the read position, so the package keeps no position file.
With the default payload `value` a message's own identity (its `message-id`) is not
carried into the reading: the source contract has no field for it. With payload `record`
each reading is one JSON object (queue, message_id, timestamp, exact header table and body
in base64, fixed order), so a repeat is recognisable by queue and message_id, also one a
RabbitMQ Shovel publishes again after its link broke (a new delivery, not flagged
redelivered; byte-identical unless the shovel stamped another `x-shovelled-timestamp`).

Sealed replay requires a nonempty stable `message_id` for each logical message,
including value-only payload mode. Republishing the same logical message keeps
its ID. A missing identity stops with an explicit encode-failure loss/configuration
issue and is never acknowledged. A verified WAL resume reconciles already sealed
redeliveries. A synchronous AMQP barrier witnesses each receipt's broker ACK before
any later checkpoint can forget that batch's identities.
