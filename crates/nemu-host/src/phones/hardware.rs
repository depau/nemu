//! The hardware of the phones: which model file each has, Nemu's own or one of the user's.

use super::*;
use crate::catalog::{AddedModel, Catalog};

impl Folder {
    pub(super) fn catalog(&self) -> Catalog {
        Catalog(self.data.join("models"))
    }

    /// The codes of all models that a user can add, Nemu's own first, in the order in which they are shown.
    pub(super) fn codes(&self) -> Vec<String> {
        let mut codes: Vec<_> = model::in_order().iter().map(|m| m.model.clone()).collect();
        let more: Vec<_> = self.catalog().models().into_iter().filter(|code| !codes.contains(code)).collect();
        codes.extend(more);
        codes
    }

    /// One for each code: Nemu's own, or the first of the user's that is right.
    pub(super) fn models(&self) -> Vec<Arc<Model>> {
        let first = |code: &String| {
            let own = known(code).ok();
            own.or_else(|| self.catalog().list(code).into_iter().find_map(|f| f.model.ok()))
        };
        self.codes().iter().filter_map(first).collect()
    }

    /// The model in this file; without a name, Nemu's own.
    pub(super) fn hardware(&self, model: &str, name: &str) -> Result<Arc<Model>, String> {
        if name.is_empty() {
            return known(model);
        }
        let file = self.catalog().find(model, name).ok_or_else(|| format!("its model file {name} is missing"))?;
        file.model.map_err(|mistake| format!("its model file {name} cannot be used: {mistake}"))
    }

    /// The model that a phone has at its next start.
    pub(super) fn model(&self, d: &Description) -> Result<Arc<Model>, String> {
        self.hardware(&code(d), text(d, "hardware"))
    }

    /// The phones that use this file.
    pub(super) fn users(&self, model: &str, name: &str) -> Vec<String> {
        let uses = |dir: &Path| read(dir).is_some_and(|d| code(&d) == model && text(&d, "hardware") == name);
        self.dirs().into_iter().filter(|(_, dir)| is_phone(dir) && uses(dir)).map(|(id, _)| id).collect()
    }
}

impl Phones {
    /// Check a model file and add it. Another one of the same name for the same model is replaced
    /// only if `replace`; its phones have the new one from their next start. Returns what became
    /// of it, by the names of `Native.kt`.
    pub fn add_model_file(&self, path: &Path, replace: bool) -> Result<Value, String> {
        let _lock = self.folder.lock()?;
        let before = self.folder.codes();
        let done = match self.folder.catalog().add(path, replace)? {
            AddedModel::Added { name, model } => json!({
                "name": name, "model": model.model, "modelName": model.name, "newModel": !before.contains(&model.model),
            }),
            AddedModel::Exists { name, model } => {
                json!({"exists": true, "name": name, "phones": self.folder.users(&model, &name), "model": model})
            }
            AddedModel::Wrong(m) => json!({"error": {"line": m.line, "reason": m.reason, "text": m.text}}),
        };
        self.folder.look();
        self.refresh();
        Ok(done)
    }

    /// Its phones have Nemu's own file from their next start. If there is none, they cannot start.
    pub fn remove_model_file(&self, model: &str, name: &str) -> Result<(), String> {
        if known(model).is_ok() {
            for id in self.folder.users(model, name) {
                self.folder.edit(&id, |d| drop(d.insert("hardware".into(), "".into())))?;
            }
        }
        let lock = self.folder.lock()?;
        self.folder.catalog().remove(model, name)?;
        self.folder.look();
        drop(lock);
        self.refresh();
        Ok(())
    }

    /// The text of a model file, for a copy. Without a name, of Nemu's own.
    pub fn model_file(&self, model: &str, name: Option<&str>) -> Result<String, String> {
        match name {
            None => model::source(model).map(Into::into),
            Some(name) => self.folder.catalog().find(model, name).map(|f| f.source),
        }
        .ok_or_else(|| "this model file is not there any more".into())
    }

    /// Give a phone the hardware in one of the user's model files, or Nemu's own, from its next start.
    pub fn set_hardware(&self, id: &str, name: Option<&str>) -> Result<(), String> {
        let name = name.unwrap_or_default();
        let d = read(&self.folder.dir(id)?).ok_or("its description is damaged")?;
        self.folder.hardware(&code(&d), name)?;
        self.folder.edit(id, |d| drop(d.insert("hardware".into(), name.into())))?;
        self.refresh();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use nemu_profile::RM561;

    use super::super::tests::{dir, phones, shown_2700, MODEL};
    use super::*;
    use crate::firmware;
    use crate::storage::testing::*;

    fn larger() -> String {
        RM561.replace("size=0x2000000", "size=0x4000000")
    }

    #[test]
    fn a_phone_has_the_present_file_at_each_start_and_never_another_one() {
        let temp = Temp::new("hardware");
        let phones = phones(&temp);
        let add = |name: &str, source: &str, replace| {
            fs::write(temp.0.join(name), source).unwrap();
            phones.add_model_file(&temp.0.join(name), replace).unwrap()
        };
        let model = |id: &str| phones.folder.model(&read(&dir(&temp, id)).unwrap());
        let shown = |id: &str| phones.list().as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
        phones.add_firmware(&firmware::testing::set(&temp.0.join("chosen"), "9.98", "black")).unwrap();

        let done = json!({"name": "test.kdl", "model": MODEL, "modelName": "Nokia 2700 classic", "newModel": false});
        assert_eq!(add("test.kdl", RM561, false), done);
        let id = phones.add(MODEL, Some("test.kdl"), None, "Test", "skin").unwrap();
        assert!(phones.add(MODEL, Some("other.kdl"), None, "Test", "skin").is_err());
        assert_eq!((shown(&id)["hardware"].clone(), shown(&id)["canStart"].clone()), (json!("test.kdl"), json!(true)));
        let own = known(MODEL).unwrap();
        assert!(model(&id).unwrap() == own);

        assert_eq!(add("test.kdl", &larger(), false), json!({"exists": true, "name": "test.kdl", "model": MODEL, "phones": [id]}));
        assert!(model(&id).unwrap() == own);
        assert_eq!(add("test.kdl", &larger(), true), done);
        assert!(model(&id).unwrap() != own, "from the next start");
        let file = &shown_2700(&phones)["files"][0];
        assert_eq!((&file["differs"], &file["phones"], &file["error"], &file["width"]), (&json!(["memory"]), &json!([id]), &Value::Null, &json!(240)));

        // the copy has it too, and the way back
        let copy = phones.folder.copy(&dir(&temp, &id), "Copy").unwrap();
        assert_eq!(shown(&copy)["hardware"], "test.kdl");
        phones.set_hardware(&copy, None).unwrap();
        assert!(model(&copy).unwrap() == own);
        assert!(phones.set_hardware(&copy, Some("other.kdl")).is_err());

        // it is not there, or damaged: no other one instead
        let path = temp.0.join("models").join(MODEL).join("test.kdl");
        fs::write(&path, larger().replace("component \"lcd\"", "component \"lcdd\"")).unwrap();
        let line = RM561.lines().position(|l| l.contains("component \"lcd\"")).unwrap() + 1;
        assert!(model(&id).unwrap_err().starts_with(&format!("its model file test.kdl cannot be used: line {line}: ")));
        assert_eq!(shown_2700(&phones)["files"][0]["error"]["line"], line);
        fs::remove_file(&path).unwrap();
        assert_eq!(model(&id).unwrap_err(), "its model file test.kdl is missing");
        assert_eq!((shown(&id)["hardwareMissing"].clone(), shown(&id)["canStart"].clone()), (json!(true), json!(false)));

        // but if the user removes it
        add("test.kdl", &larger(), false);
        phones.remove_model_file(MODEL, "test.kdl").unwrap();
        assert_eq!((shown(&id)["hardware"].clone(), shown(&id)["canStart"].clone()), (json!(""), json!(true)));
        assert_eq!(shown_2700(&phones)["files"], json!([]));
        assert_eq!(phones.model_file(MODEL, None).unwrap(), RM561);
    }

    #[test]
    fn a_file_that_does_not_fit_the_storage_starts_nothing() {
        let temp = Temp::new("hardware-size");
        let phones = phones(&temp);
        let id = phones.add(MODEL, None, None, "Test", "skin").unwrap();
        fake(&dir(&temp, &id).join("state"), 5);
        let file = temp.0.join("small.kdl");
        fs::write(&file, RM561.replace("size=0x4000000", "size=0x2000000")).unwrap();
        assert_eq!(phones.add_model_file(&file, false).unwrap()["name"], "small.kdl");
        phones.set_hardware(&id, Some("small.kdl")).unwrap();
        let nor = dir(&temp, &id).join("state/nor.bin");
        let before = (fs::metadata(&nor).unwrap().modified().unwrap(), fs::read(&nor).unwrap());

        let phone = phones.phone(phones.open(&id).unwrap()).unwrap();
        phone.start();
        let mut seen = 0;
        while phone.with_status(|s| s.start_error.is_none()) {
            seen = phone.wait_for_change(seen, Duration::from_secs(10)).expect("it answers");
        }
        let said = "The model file does not fit this phone: its storage has 64 MB, the file says 32 MB.";
        assert_eq!(phone.with_status(|s| s.start_error.clone()).unwrap(), said);
        phone.close();
        assert!(before == (fs::metadata(&nor).unwrap().modified().unwrap(), fs::read(&nor).unwrap()));
    }

    #[test]
    fn a_file_can_bring_a_model_that_nemu_does_not_have() {
        let temp = Temp::new("hardware-new");
        let phones = phones(&temp);
        let file = temp.0.join("mine.kdl");
        fs::write(&file, RM561.replace("model \"RM-561\"", "model \"RM-999\"")).unwrap();
        assert!(phones.add("RM-999", None, None, "New", "skin").is_err());
        assert_eq!(phones.add_model_file(&file, false).unwrap()["newModel"], true);
        let models = phones.models();
        let new = models.as_array().unwrap().last().unwrap();
        assert_eq!((&new["model"], &new["builtIn"], &new["files"][0]["name"]), (&json!("RM-999"), &json!(false), &json!("mine.kdl")));

        let id = phones.add("RM-999", None, None, "New", "skin").unwrap();
        assert_eq!(phones.list()[0]["hardware"], "mine.kdl");
        assert!(phones.set_hardware(&id, None).is_err(), "Nemu has none");
        let program = firmware::testing::part(&temp.0, "a", nemu_firmware::Part::Program, "RM-999", "1.00", "");
        assert_eq!(phones.add_firmware(&[program]).unwrap().incomplete.len(), 1, "its firmware is known now");
        phones.remove_model_file("RM-999", "mine.kdl").unwrap();
        assert_eq!((&phones.list()[0]["hardwareMissing"], &phones.list()[0]["canStart"]), (&json!(true), &json!(false)));
    }
}
