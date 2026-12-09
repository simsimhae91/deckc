# ECMA-376 schemas (test data)

`tests/pptx.rs` validates every XML part that deckc writes against these schemas with `xmllint`.

- `opc/`: ECMA-376 5th edition, Part 2 (Open Packaging Conventions) schemas.
- `transitional/`: ECMA-376 5th edition, Part 4 (Transitional) schemas.
- `dc/`: the Dublin Core schemas that `opc-coreProperties.xsd` imports (DCMI).
- `catalog.xml`: maps the schema locations to these local files.

These files are © Ecma International and DCMI, respectively, as published with the standards.
They are not covered by deckc's license.
