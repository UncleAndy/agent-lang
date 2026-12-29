agentlang 0.1;
module alerts;

enum Fault { Unavailable, Rejected, UnknownOutcome }

external load() -> Result<List<U64>, Fault> !{read(samples)} variable once;
external save(count: Nat) -> Result<Unit, Fault> !{write(summary)} variable once;

fn high(x: U64) -> Bool !pure
    ensures core::eq(result, core::gt(x, 10u64));
{
    @above: Bool = core::gt(x, 10u64);
    return @above;
}

fn count_high(xs: List<U64>) -> Nat !pure
    ensures core::le(result, core::len(xs));
{
    @kept: List<U64> = core::filter(xs, &high);
    @count: Nat = core::len(@kept);
    return @count;
}

fn publish(xs: List<U64>) -> Result<Unit, Fault> !{write(summary)} {
    @count: Nat = count_high(xs);
    @saved: Result<Unit, Fault> = save(@count);
    return @saved;
}

fn propagate(reason: Fault) -> Result<Unit, Fault> !pure {
    @failure: Result<Unit, Fault> = core::err(reason);
    return @failure;
}

fn run() -> Result<Unit, Fault> !{read(samples), write(summary)} {
    @batch: Result<List<U64>, Fault> = load();
    @report: Result<Unit, Fault> = core::case_result(@batch, &publish, &propagate);
    return @report;
}
