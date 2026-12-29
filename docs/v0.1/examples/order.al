agentlang 0.1;
module order;

external inspect() -> Text !{read(journal)} variable once;
external mark() -> Unit !{write(journal)} variable once;

fn snapshot() -> Text !{read(journal), write(journal)} {
    @before: Text = inspect();
    @marked: Unit = mark() after @before;
    return @before;
}
