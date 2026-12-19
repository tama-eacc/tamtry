import { DOCS } from "@/lib/docs";

export function DocsPage() {
  return (
    <article className="page prose" lang="en">
      <div className="page-head">
        <p className="kicker">Spec</p>
        <h1>{DOCS.title}</h1>
      </div>
      <p>{DOCS.lede}</p>
      {DOCS.blocks.map((block) => (
        <section key={block.heading}>
          <h3>{block.heading}</h3>
          <p>{block.body}</p>
        </section>
      ))}
    </article>
  );
}
