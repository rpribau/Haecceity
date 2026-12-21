---
name: pdf-forms
description: Use when filling, flattening or reading fields of PDF forms. Explains the tooling this project uses for PDF forms.
---
Fill PDF forms with `qpdf` and the scripts in `tools/pdf/`. Never edit a PDF by hand. Flatten a form only after
every field is filled, then check it with `qpdf --check <file>`.
