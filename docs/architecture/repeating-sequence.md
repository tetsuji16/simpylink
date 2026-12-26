# Continuous Repeating Sequence (#325)

The [R2026b Repeating Sequence documentation](https://www.mathworks.com/help/simulink/slref/repeatingsequence.html)
describes a scalar, double-valued periodic source with linear interpolation.
SimpyLink's initial supported subset starts simulation at zero and accepts
literal or existing workspace row/column vectors `rep_seq_t` and `rep_seq_y`;
both default to `[0 2]`. Lengths must agree and be at least two, all elements
finite, and time values strictly increasing from zero. The last time is the
period. At the wrap the exposed value is the first output value, not the last.

The compiler produces exact decimal knot identities using the same timing
contract as Pulse and the scheduler. It rejects collapsed distinct knots and
limits generated knots (including necessary following interval endpoints) to
100,000 across Repeating Sequence blocks; parameter vectors are also bounded.
Generated Python evaluates the piecewise affine value at canonical exact
decimal knots and major-time identities, using the existing scheduler's
endpoint map (shared with Transport Delay). Arbitrary interior solver stages
use their actual binary64 time. Affine arithmetic uses exact rational values
and converts the final result once; the periodic source's waveform does not
stretch merely because adjacent canonical times have unequal float rounding. A preceding solver interval evaluates its final stage at
the left limit; a major output or next interval beginning at the same wrap
sees the reset value. No floating modulo or epsilon is used to identify wraps.
A needed following knot that cannot be represented is diagnosed.

The GUI Sources registry retains the existing common Quick Insert order.
The SLX mapper recognizes the documented library source as a Reference;
effective last InstanceData values precede direct properties, edits update
that same owner and fresh exports use the same masked layout. Unsupported
nested XML or ambiguous mask metadata is not silently simulated or flattened:
preserved packages retain original content/structure on unrelated edits,
while unsupported parameter edits and fresh export are refused. Native SLX
layout and behavior have not been measured against R2026b.

Out of scope: nonzero simulation start or first time, Repeating Sequence
Interpolated/Stair, custom mask bodies, multidimensional/typed outputs,
arbitrary MATLAB evaluation. No native parity claim.
