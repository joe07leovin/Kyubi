//! One copy of the AMQP 0-9-1 pieces the RabbitMQ destination and source
//! packages share: the frame and method codec, the client handshake with login,
//! and the connection core of the loopback broker simulators.
pub mod amqp;
pub mod client;
pub mod simulator;
