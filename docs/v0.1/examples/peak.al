agentlang 0.1;
module peak;

record Pair { a: U64, b: U64 }

external larger(a: U64, b: U64) -> U64 !pure stable idempotent {
    ensures core::ge(result, a);
    ensures core::ge(result, b);
    ensures core::or(core::eq(result, a), core::eq(result, b));
}

fn maximum(xs: List<U64>) -> U64 !pure {
    @peak: U64 = core::fold(xs, 0u64, &larger);
    return @peak;
}

fn left(p: Pair) -> U64 !pure {
    return p.a;
}

fn right(p: Pair) -> U64 !pure {
    return p.b;
}

fn local_larger(a: U64, b: U64) -> U64 !pure
    ensures core::ge(result, a);
    ensures core::ge(result, b);
    ensures core::or(core::eq(result, a), core::eq(result, b));
{
    @pair: Pair = Pair(a, b);
    @first: Bool = core::ge(a, b);
    @value: U64 = core::choose(@first, @pair, &left, &right);
    return @value;
}
