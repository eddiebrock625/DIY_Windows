fn main() {
    embed_resource::compile("resources/engine.rc", embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed Windows resources");
}
