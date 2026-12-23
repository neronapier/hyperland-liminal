//! Draws the wallpapers and the boot images of Liminal OS. Everything comes from one idea: an
//! arched opening and the light that falls from it.
mod boot;
mod wall;

type Res<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn main() -> Res {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["fondos", out] => wall::all(out.as_ref(), 3840, 2160),
        ["fondos", out, height] => {
            let h: u32 = height.parse()?;
            wall::all(out.as_ref(), h * 16 / 9, h)
        }
        ["inicio", wallpapers, out] => wall::login(wallpapers.as_ref(), out.as_ref()),
        ["arranque", out] => boot::all(out.as_ref()),
        _ => {
            Err("uso: liminal-marca fondos <carpeta> [alto] | inicio <carpeta de los fondos> <imagen> | arranque <carpeta>"
                .into())
        }
    }
}
