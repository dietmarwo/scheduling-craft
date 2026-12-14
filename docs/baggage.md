# Outbound baggage handling

`terminal.Baggage` assigns each flight to a carousel, chooses a station count
and schedules handling and storage depletion. Inputs give each flight's arrival
profile from its earliest handling period and optional station bounds for each
carousel. Storage capacity is given for each period and may already reflect
reservations. Handling uses the half-open interval from the chosen start to the
flight end. Peak intervals include both endpoints.

The checker advances individual baggage profiles and sums their conveyor and
storage workloads per period. It independently checks station and parking
usage and requires each reported threshold to cover its carousel's peak
overshoot. The objective adds the penalties of the reported threshold
indicators.

Construction tries start periods and station counts, comparing the additional
load on feasible carousels. Restarts vary flight order and sampled depletion
starts. Repair removes flights around costly peaks and reinserts them into
feasible profiles. Search stops early when it reaches zero penalty.

[Paper](https://doi.org/10.1287/trsc.2017.0739)
