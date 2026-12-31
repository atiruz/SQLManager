//! Menús en la barra del sistema de macOS. Se añaden al menú que ya crea la
//! ventana; no llevan atajos propios para no quitarle teclas al editor.
use crate::core::i18n::tr;
use super::palette::MENUS;
use objc2::rc::Retained;
use objc2::{declare_class, msg_send_id, mutability, sel, ClassType, DeclaredClass};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};

struct Ivars {
    send: Box<dyn Fn(usize)>,
}

declare_class!(
    struct Target;

    unsafe impl ClassType for Target {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "PgManagerRTMenu";
    }

    impl DeclaredClass for Target {
        type Ivars = Ivars;
    }

    unsafe impl Target {
        #[method(run:)]
        fn run(&self, item: &NSMenuItem) {
            (self.ivars().send)(unsafe { item.tag() } as usize);
        }
    }
);

/// `send` recibe la posición de la orden contando todas las de [`MENUS`].
pub fn install(send: impl Fn(usize) + 'static) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(main) = (unsafe { NSApplication::sharedApplication(mtm).mainMenu() }) else { return };
    let this = mtm.alloc::<Target>().set_ivars(Ivars { send: Box::new(send) });
    let target: Retained<Target> = unsafe { msg_send_id![super(this), init] };
    let mut tag = 0;
    for (title, commands) in MENUS {
        let menu = unsafe { NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str(tr(title))) };
        for command in commands {
            let Some(command) = command else {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            };
            let label = command.label().replace("  ⌘K", "");
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc(),
                    &NSString::from_str(&label),
                    Some(sel!(run:)),
                    &NSString::from_str(""),
                )
            };
            unsafe {
                item.setTarget(Some(&target));
                item.setTag(tag);
            }
            menu.addItem(&item);
            tag += 1;
        }
        let holder = NSMenuItem::new(mtm);
        holder.setSubmenu(Some(&menu));
        main.addItem(&holder);
    }
    // Los elementos no retienen a su destino: debe durar tanto como la app.
    std::mem::forget(target);
}
