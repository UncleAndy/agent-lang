agentlang 0.1;
module euclid;

record State { a: U64, b: U64 }

fn active(s: State) -> Bool !pure {
    @more: Bool = core::gt(s.b, 0u64);
    return @more;
}

fn step(s: State) -> State !pure
    requires core::gt(s.b, 0u64);
    ensures core::lt(result.b, s.b);
{
    @r: U64 = core::rem(s.a, s.b);
    @next: State = State(s.b, @r);
    return @next;
}

fn gcd(a: U64, b: U64) -> U64 !pure {
    @initial: State = State(a, b);
    @final: State = core::iterate_while(@initial, &active, &step);
    return @final.a;
}
