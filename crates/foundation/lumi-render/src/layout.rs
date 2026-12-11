use taffy::prelude::*;

#[derive(Default)]
pub struct LayoutTree {
    tree: TaffyTree<()>,
}

impl LayoutTree {
    pub fn node(&mut self, style: Style, children: &[NodeId]) -> Result<NodeId, taffy::TaffyError> {
        self.tree.new_with_children(style, children)
    }

    pub fn compute(
        &mut self,
        root: NodeId,
        width: f32,
        height: f32,
    ) -> Result<(), taffy::TaffyError> {
        self.tree.compute_layout(
            root,
            Size {
                width: AvailableSpace::Definite(width),
                height: AvailableSpace::Definite(height),
            },
        )
    }

    /// Physical pixels relative to the parent node.
    pub fn bounds(&self, id: NodeId) -> Result<[f32; 4], taffy::TaffyError> {
        let layout = self.tree.layout(id)?;
        Ok([
            layout.location.x,
            layout.location.y,
            layout.size.width,
            layout.size.height,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_children_with_gap_and_wraps_on_resize() {
        let mut tree = LayoutTree::default();
        let button = Style {
            size: Size {
                width: length(30.0_f32),
                height: length(20.0_f32),
            },
            ..Default::default()
        };
        let a = tree.node(button.clone(), &[]).unwrap();
        let b = tree.node(button, &[]).unwrap();
        let make_row = |width| Style {
            size: Size {
                width: length(width),
                height: auto(),
            },
            gap: Size {
                width: length(10.0_f32),
                height: length(5.0_f32),
            },
            justify_content: Some(JustifyContent::Center),
            flex_wrap: FlexWrap::Wrap,
            ..Default::default()
        };
        let row = tree.node(make_row(100.0_f32), &[a, b]).unwrap();
        tree.compute(row, 100.0, 100.0).unwrap();
        assert_eq!(tree.bounds(a).unwrap(), [15.0, 0.0, 30.0, 20.0]);
        assert_eq!(tree.bounds(b).unwrap(), [55.0, 0.0, 30.0, 20.0]);
        tree.tree.set_style(row, make_row(60.0_f32)).unwrap();
        tree.compute(row, 60.0, 100.0).unwrap();
        assert_eq!(tree.bounds(b).unwrap(), [15.0, 25.0, 30.0, 20.0]);
    }
}
