agentlang 0.1;
module filters;

fn high(x: U64) -> Bool !pure
    ensures core::eq(result, core::gt(x, 10u64));
{
    @above: Bool = core::gt(x, 10u64);
    return @above;
}

