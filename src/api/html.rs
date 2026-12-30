use super::Api;

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(super) fn page(api: &Api) -> String {
    let mut page = String::from(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Clot API</title>
<style>
body{font:1rem/1.6 system-ui;background:#faf9f5;color:#282725;max-width:52rem;margin:auto;padding:5vw;overflow-wrap:anywhere}
header,small{font: .85rem monospace;color:#765245}h1{font-size:2rem;margin:.5rem 0 1rem}input{box-sizing:border-box;width:100%;padding:.85rem 1rem;border:1px solid #afa69c;border-radius:.5rem;font:inherit}article{padding:1.5rem 0;border-bottom:1px solid #ddd7ce}h2{font:600 1rem/1.6 monospace;color:#035a50;margin:0}p{white-space:pre-wrap}dt{font-family:monospace}dd{margin-left:1rem}
</style><main><header>CLOT / API</header><h1>"#,
    );
    page.push_str(&escape(&api.path));
    page.push_str(r#"</h1><input type="search" aria-label="Filter functions" placeholder="Filter by function, type or description"><div role="status"></div>"#);
    for entry in &api.functions {
        page.push_str(&format!(
            "<article><h2>{}</h2><p>{}</p><dl>",
            escape(&entry.signature),
            escape(&entry.description)
        ));
        for arg in &entry.arguments {
            if !arg.description.is_empty() {
                page.push_str(&format!(
                    "<dt>{}</dt><dd>{}</dd>",
                    escape(&arg.name),
                    escape(&arg.description)
                ));
            }
        }
        page.push_str(&format!(
            "</dl><small>{}</small></article>",
            escape(&entry.location)
        ));
    }
    page.push_str(r#"</main><script>
const field=document.querySelector('input'),items=[...document.querySelectorAll('article')];
function filter(){const term=field.value.trim().toLowerCase();for(const item of items)item.hidden=!item.textContent.toLowerCase().includes(term);document.querySelector('[role=status]').textContent=items.some(item=>!item.hidden)?'':'No matching functions'}
field.addEventListener('input',filter);filter();
</script></html>"#);
    page
}
