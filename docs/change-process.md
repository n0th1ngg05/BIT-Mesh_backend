# Change Process

**Locked:** confirmed behaviour and parameters, top-level layout, module responsibilities, dependency rules.
**Free to change:** files and code inside a module that keep to these.

To change something locked, or to close an open item:
1. Consult the teammate in `ownership.md`.
2. Get approval. Team design changes need team approval.
3. Add `decisions/NNNN-short-name.md` stating what, why, who approved, date and affected modules.
4. In the same change, update the affected documents and `config/baseline.toml`.
5. Move the item out of `open-items.md` and cite the decision record. Never reuse an OPEN ID.

New unknowns get a new OPEN ID. A temporary stand-in also needs a decision record before it is built.
