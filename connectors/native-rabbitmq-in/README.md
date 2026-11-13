# RabbitMQ consume in

Reads messages from existing RabbitMQ queues over AMQP 0-9-1 (plaintext, SASL PLAIN or
ANONYMOUS, RabbitMQ 3.8.0 or newer). One channel is one queue.

**May repeat after a crash, never skips.** A delivery is acknowledged to the broker only
when the host asks for the next read, that is after the previous read's messages were
handed over. Whatever is unacknowledged when the package, the connection or the host
stops goes back to the queue and is delivered again, marked with status `1`
(redelivered). The broker keeps the read position, so the package keeps no position file.
A message's own identity (its `message-id`) is not carried into the reading: the source
contract has no field for it.
