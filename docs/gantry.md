# Cooperative gantry cranes

`terminal.Gantry` schedules two cranes on the integer slots from zero through
`end_slot`. The seaside crane lifts containers from slot zero in the input order.
An optional transfer uses an interior slot. The landside crane drops outbound
containers at `end_slot` within their finish windows. Serve every outbound
container due by seaside completion and at least one container sharing the next
deadline, when that group exists.

The solution stores both crane positions at every tick and the beginning of
each lift and drop. Services occupy `service` ticks. The checker tests the
positions at both boundaries of every service, crane separation and movement at
every tick, pickup order and handover timing. The objective is the last seaside delivery completion.

The search inserts outbound jobs among the seaside services and tries different
transfer slots. It retimes pairs of candidate paths with a dynamic program that
can advance either or both crane paths at each tick. The search explores a
bounded subset of service orders and paths.

[Paper](https://doi.org/10.1016/j.ejor.2018.07.045)
